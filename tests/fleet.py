import http.server
import json
import os
import pathlib
import subprocess
import tempfile
import threading
import time

from panel import base, binary, call, children, initialize, s, url, wait


class Service(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(str(self.server.server_port).encode())

    def log_message(self, *args):
        pass


def launch(folder):
    password=initialize(folder)
    nodes=[]
    roots=[]
    for i,name in enumerate(["Tehran","Frankfurt","Helsinki"]):
        node=call("/nodes",dict(name=name,address="127.0.0.1",api_port=21615+i,tags=[],country_code=["IR","DE","FI"][i],lat=30,lon=30,allowed_ips=["127.0.0.1"]),"POST",201)
        nodes.append(node["id"])
        key=call("/nodes/"+node["id"]+"/agent-key/rotate",{},"POST",201)["raw_token"]
        r=s.get(url+"/tunnels/metrics",headers={"Authorization":"Bearer "+key})
        assert r.status_code==403
        p=pathlib.Path(folder)/name
        p.mkdir(mode=0o700)
        (p/"node.key").write_text(key)
        roots.append(p)

    def start(index):
        child=subprocess.Popen([binary,"agent","--panel",base,"--key-file","node.key",
                "--allow-peer","127.0.0.1","--allow-link","21611,21612,21620",
                "--allow-listen","21610,21621","--allow-target","21613,21614"],cwd=roots[index])
        children.append(child)
        return child

    agents=[start(i) for i in range(3)]
    wait(lambda:len([p for p in call("/tunnels")["peers"] if p["protocol"]>=3])==3)
    spec=dict(name="Frankfurt",ingress=nodes[0],exit=nodes[1],enabled=True,reverse=True,transport="h2",
              group="eu",priority=1,endpoints=["127.0.0.1:21611"],maps=[dict(listen=21610,target=21613,udp=False)])
    spare=dict(spec,name="Helsinki",exit=nodes[2],compact=True,priority=2,transport="wss",
               endpoints=["127.0.0.1:21612"],maps=[dict(listen=21610,target=21614,udp=False)])
    a=call("/tunnels",spec,"PUT")
    call("/tunnels",dict(spare,group=""),"PUT",409)
    call("/tunnels",dict(spare,exit=nodes[1]),"PUT",409)
    call("/tunnels",dict(spare,maps=[dict(listen=21621,target=21614,udp=False)]),"PUT",409)
    call("/tunnels",dict(spare,maps=[dict(listen=21610,target=21614,udp=True)]),"PUT",400)
    b=call("/tunnels",spare,"PUT")
    c=call("/tunnels",dict(spare,name="QUIC",group="",transport="quic",priority=0,
              endpoints=["127.0.0.1:21620"],maps=[dict(listen=21621,target=21614,udp=False)]),"PUT")

    def report(t):
        return next((r for peer in call("/tunnels")["peers"] if peer["node"]==nodes[0] for r in peer["reports"]
                     if r["id"]==t["id"] and r["revision"]==t["revision"] and r["status"]==t["transport"]),None)

    def action(t,verb,code=200):
        return call("/tunnels/"+t["id"]+"/actions",dict(action=verb,revision=t["revision"]),"POST",code)

    def request():
        return s.get("http://127.0.0.1:21610",timeout=2).text

    wait(lambda:all(report(t) for t in (a,b,c)))
    assert report(b)["compact"]
    assert request()=="21613"
    action(a,"start")
    action(a,"start",409)
    for t in [a,b,c]:
        action(t,"probe")
        action(t,"probe",409)
    wait(lambda:all((report(t) or {}).get("kbps",0)>0 for t in (a,b,c)))
    print("PASS H2, WSS, QUIC probes", [report(t)["kbps"] for t in (a,b,c)],flush=True)
    token=call("/system/api-keys",dict(name="monitor",scope="read_only"),"POST",201)["raw_token"]
    hdr={"Authorization":"Bearer "+token}
    metrics=s.get(url+"/tunnels/metrics",headers=hdr,timeout=5)
    assert s.get(url+"/tunnels",headers=hdr,timeout=5).status_code==403
    assert s.post(url+"/tunnels/"+a["id"]+"/actions",headers=hdr,json=dict(action="stop",revision=a["revision"]),timeout=5).status_code==403
    assert metrics.ok and "thehole_test_kbps" in metrics.text and "thehole_link_up" in metrics.text
    assert "127.0.0.1" not in metrics.text and "Frankfurt" not in metrics.text
    assert "thehole_agent_rss_bytes" in metrics.text
    print("PASS authenticated Prometheus and group validation",flush=True)
    wait(lambda:call("/tunnels")["checks"][a["id"]]["watch"]["samples"]>=2)
    if os.getenv("FLEET_UI"):
        subprocess.run(["node",os.environ["FLEET_UI"]],input=password.encode(),check=True)
    agents[1].terminate()
    agents[1].wait(timeout=8)
    wait(lambda:request()=="21614")
    wait(lambda:(report(b) or {}).get("switches",0)>0)
    print("PASS independent exit failover to WSS",flush=True)
    agents[1]=start(1)
    wait(lambda:request()=="21613")
    wait(lambda:(report(a) or {}).get("switches",0)>0)
    wait(lambda:call("/tunnels")["checks"][a["id"]]["watch"]["offline_events"]>=1)
    watch=action(a,"stop")["watch"]
    assert watch["stop"] and watch["peak_rss"]>0 and watch["covered"]>0
    print("PASS preferred exit recovery and passive monitor",watch,flush=True)
    updated=call("/tunnels",dict(b,priority=1),"PUT")
    action(b,"start",409)
    wait(lambda:report(updated))
    assert request() in ("21613","21614")
    assert b["id"] not in call("/tunnels")["checks"]
    print("PASS equal tier routing and revision guard",flush=True)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        servers=[]
        try:
            for port in [21613,21614]:
                server=http.server.ThreadingHTTPServer(("127.0.0.1",port),Service)
                servers.append(server)
                threading.Thread(target=server.serve_forever,daemon=True).start()
            launch(folder)
        finally:
            for p in children:
                p.terminate()
            for p in children:
                p.wait(timeout=10)
            for server in servers:
                server.shutdown()
                server.server_close()
