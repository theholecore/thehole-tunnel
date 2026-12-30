import http.server
import json
import os
import pathlib
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
import requests

panel, binary = [str(pathlib.Path(f).resolve()) for f in sys.argv[1:3]]
base = "http://127.0.0.1:21510"
url = base+"/api/v1"
s = requests.Session()
s.trust_env = False
children = []


def call(path, body=None, method="GET", code=200):
    r = s.request(method, url + path, json=body, timeout=15)
    assert r.status_code == code, (path,r.status_code,r.text[:200])
    return r.json() if r.content else None


def wait(fn, seconds=30):
    end = time.monotonic()+seconds
    while time.monotonic()<end:
        try:
            if fn():
                return
        except (OSError, requests.ConnectionError):
            pass
        time.sleep(.25)
    raise RuntimeError("timeout waiting for "+fn.__name__)


def initialize(folder):
    password=secrets.token_urlsafe(24)
    env=dict(os.environ,DIDVAN_LISTEN="127.0.0.1:21510",DIDVAN_DATABASE_URL="sqlite://lab.db",DIDVAN_INIT_USERNAME="labadmin",DIDVAN_INIT_PASSWORD=password,DIDVAN_MASTER_KEY=secrets.token_hex(32),DIDVAN_ZURVAN_BIN="/nonexistent",DIDVAN_ZURVAN_API="http://127.0.0.1:21519",HTTP_PROXY="http://127.0.0.1:21519",HTTPS_PROXY="http://127.0.0.1:21519",NO_PROXY="127.0.0.1")
    env.pop("THEHOLE_LEDGER",None)
    env.pop("GOZAR_EXTERNAL_CORE",None)
    children.append(subprocess.Popen([panel],cwd=folder,env=env))
    wait(lambda:s.get(url+"/auth/status",timeout=1).ok)
    login=call("/auth/login",dict(username="labadmin",password=password),"POST")
    s.headers["X-CSRF-Token"]=login["csrf_token"]
    return password


def launch(folder):
    initialize(folder)
    nodes=[]
    for i,name in enumerate(["Tehran","Frankfurt"]):
        node=call("/nodes",dict(name=name,address="127.0.0.1",api_port=21515+i,tags=[],country_code=["IR","DE"][i],lat=30,lon=30,allowed_ips=["127.0.0.1"]),"POST",201)
        nodes.append(node["id"])
        key=call("/nodes/"+node["id"]+"/agent-key/rotate",{},"POST",201)["raw_token"]
        r=s.get(url+"/tunnels",headers={"Authorization":"Bearer "+key})
        assert r.status_code==403
        p=pathlib.Path(folder)/name
        p.mkdir(mode=0o700)
        (p/"node.key").write_text(key)
        children.append(subprocess.Popen([binary,*(["--lean"] if os.getenv("TUNNEL_LEAN")=="1" else []),"agent","--panel",base,"--key-file","node.key","--allow-peer","127.0.0.1","--allow-link","21511","--allow-listen","21512,21514","--allow-target","21513,21517"],cwd=p))
    wait(lambda:len(call("/tunnels")["peers"])==2)
    spec=dict(name="Tehran to Frankfurt",ingress=nodes[0],exit=nodes[1],enabled=True,reverse=True,transport="h2",endpoints=["127.0.0.1:21511"],maps=[dict(listen=21512,target=21513,udp=False)])
    t=call("/tunnels",spec,"PUT")
    call("/tunnels",spec,"PUT",409)
    def connected():
        status=call("/tunnels")
        return sum(1 for peer in status["peers"] for r in peer["reports"] if r["revision"]==t["revision"] and r["status"]==t["transport"])==2
    wait(connected)
    wait(lambda:s.get("http://127.0.0.1:21512",timeout=2).text=="local test")
    print("PASS panel: node scope, registration, conflict, H2 and live status",flush=True)
    for extras in [[21513],[21515,21515],[0],[1,2,3,4]]:
        call("/tunnels",dict(t,maps=[dict(listen=21512,target=21513,udp=False,backups=extras)]),"PUT",400)
    with socket.create_connection(("127.0.0.1",21512),timeout=4) as keep:
        keep.sendall(b"GET / HTTP/1.0\r\n")
        time.sleep(.2)
        t=call("/tunnels",dict(t,maps=[dict(listen=21512,target=21517,udp=False,backups=[21513])]),"PUT")
        wait(connected)
        keep.sendall(b"Host: localhost\r\n\r\n")
        assert b"local test" in keep.makefile("rb").read()
    assert s.get("http://127.0.0.1:21512",timeout=3).text=="local test"
    def failover():
        return any(r["revision"]==t["revision"] and r["failovers"]>0 and r["dial_errors"]>0 and r["connections"]==1 for peer in call("/tunnels")["peers"] for r in peer["reports"])
    wait(failover)
    print("PASS panel: live TCP update, fallback and metrics",flush=True)
    old=t
    t=call("/tunnels",dict(t,transport="quic",reverse=False,maps=[dict(listen=21514,target=21513,udp=False)]),"PUT")
    call("/tunnels",old,"PUT",409)
    wait(connected)
    wait(lambda:s.get("http://127.0.0.1:21514",timeout=2).text=="local test")
    t=call("/tunnels",dict(t,maps=[dict(listen=21514,target=21513,udp=False,backups=[21519])]),"PUT")
    def denied():
        return any(r["revision"]==t["revision"] and r["status"]=="denied" for peer in call("/tunnels")["peers"] for r in peer["reports"])
    wait(denied)
    print("PASS local policy blocked unapproved service",flush=True)
    t=call("/tunnels",dict(t,enabled=False),"PUT")
    def closed():
        with socket.socket() as sock:
            return sock.connect_ex(("127.0.0.1",21514))!=0
    wait(closed)
    call("/tunnels/"+t["id"],method="DELETE",code=204)
    assert not call("/tunnels")["tunnels"]
    print("PASS panel: edit, direct QUIC, stale update rejected, stop and delete",flush=True)
    if "--expiry" in sys.argv:
        t=call("/tunnels",spec,"PUT")
        wait(connected)
        children[0].terminate()
        children[0].wait(timeout=10)
        time.sleep(10)
        wait(lambda:s.get("http://127.0.0.1:21512",timeout=2).text=="local test",seconds=3)
        def expired():
            with socket.socket() as sock:
                return sock.connect_ex(("127.0.0.1",21512))!=0
        wait(expired,seconds=55)
        print("PASS controller outage: short grace and subsequent expiry",flush=True)


class Echo(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"local test")


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        server=http.server.ThreadingHTTPServer(("127.0.0.1",21513),Echo)
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            launch(folder)
        finally:
            for p in children:
                p.terminate()
            for p in children:
                p.wait(timeout=10)
            server.shutdown()
