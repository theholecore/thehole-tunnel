"""Use two independently authorized CLI nodes and the real Gozar server on loopback."""
import http.server
import json
from pathlib import Path
import socket
import subprocess as sp
import tempfile
import threading
import time

from panel import base, binary, call, children, initialize, s, url, wait, Echo


def execute(path, action, *options, data=None, success=True):
    run=sp.run([binary,action,"--dir",path,*options],input=data,capture_output=True,timeout=12)
    assert (run.returncode==0)==success,(action,run.returncode,run.stderr[-300:])
    return run


def controller(path):
    proc=sp.Popen([binary,"controller","--dir",path])
    children.append(proc)
    return proc


def setup(folder):
    password=initialize(folder)
    a,b=folder/"iran",folder/"exit"
    nodes=[]
    keys=[]
    for i,where in enumerate([a,b]):
        node=call("/nodes",dict(name=where.name,address="127.0.0.1",api_port=25520+i,tags=[],country_code=["IR","DE"][i],lat=30,lon=30,allowed_ips=["127.0.0.1"]),"POST",201)
        nodes.append(node["id"])
        key=call("/nodes/"+node["id"]+"/agent-key/rotate",{},"POST",201)["raw_token"]
        keys.append(key)
        execute(where,"panel","--url",base,"--save-only","--allow-target","25517",data=(key+"\n").encode())
        assert (where/".gozar").stat().st_mode & 0o777 == 0o600
        assert s.get(url+"/tunnels",headers={"Authorization":"Bearer "+key}).status_code==403
    execute(folder/"oops","panel","--url",base,"--save-only",data=b"dv_live_bad\n",success=False)
    assert not (folder/"oops/.gozar").exists()
    print("PASS panel binding, private storage, unauthorized key rejected",flush=True)
    agent=controller(a)
    wait(lambda:len(call("/tunnels")["peers"])==1)
    host=sp.Popen([binary,"create","--dir",a,"--endpoint","127.0.0.1:25810","--map","25811:25512","--name","cli-lab","--transport","h2","--pool","4"],stdout=sp.PIPE)
    children.append(host)
    raw=host.stdout.readline()
    assert raw.startswith(b"thehole://")
    execute(folder/"standalone","addtunnel","--yes",data=raw,success=False)
    execute(b,"addtunnel","--name","peer","--yes",data=raw)
    assert host.wait(10)==0
    assert json.loads((b/"peer.json").read_text())["managed"]
    time.sleep(4)
    assert not call("/tunnels")["tunnels"]
    print("PASS one approval cannot create a tunnel, standalone mismatch rejected",flush=True)
    controller(b)
    def connected():
        snapshot=call("/tunnels")
        if not snapshot["tunnels"]:
            return False
        t=snapshot["tunnels"][0]
        return sum(1 for peer in snapshot["peers"] for r in peer["reports"] if r["revision"]==t["revision"] and r["status"]==t["transport"])==2
    wait(connected,45)
    snap=call("/tunnels")
    assert len(snap["tunnels"])==1
    t=snap["tunnels"][0]
    assert t["pool"]==4
    assert snap["cli"]==[t["id"]] and [t["ingress"],t["exit"]]==nodes and t["name"]=="cli-lab"
    assert all(k not in json.dumps(snap) for k in keys)
    assert raw.strip() not in json.dumps(snap).encode()
    def data_ok():
        return s.get("http://127.0.0.1:25811",timeout=2).text=="local test"
    wait(data_ok)
    wait(lambda:b"h2" in execute(a,"status","cli-lab").stdout)
    print("PASS two CLI nodes enrolled exactly once, HTTP round trip and live CLI status",flush=True)
    import os
    if os.getenv("THT_QUALITY"):
        from quality import verify
        return verify(t,folder,*nodes,connected,data_ok)
    for transport in ("tcp","tcpmux","h2","wss"):
        t=call("/tunnels",dict(t,transport=transport,pool=4),"PUT")
        wait(connected)
        wait(data_ok)
        checks="/tunnels/"+t["id"]+"/actions"
        def action(kind):
            return call(checks,dict(action=kind,revision=t["revision"]),"POST")
        action("start")
        action("probe")
        def measured():
            view=call("/tunnels")
            reports=[r for peer in view["peers"] if peer["protocol"]>=4 for r in peer["reports"] if r["revision"]==t["revision"]]
            return len(reports)==2 and all(r.get("lanes") and r.get("agent_cpu_milli") is not None and r.get("tx_bps") is not None for r in reports) and any(r["kbps"]>0 for r in reports)
        wait(measured)
        if transport=="tcpmux":
            import os
            if os.getenv("TUNNEL_V6_UI"):
                sp.run(["node",os.environ["TUNNEL_V6_UI"]],input=password.encode(),check=True)
        assert action("stop")["watch"]["samples"]>0
        print("PASS panel transport, CPU, throughput, lanes, probe and monitoring",transport,flush=True)
    for invalid in [dict(transport="tcp",maps=[dict(listen=25811,target=25512,udp=True)]),dict(pool=9),dict(transport="quic",pool=2)]:
        call("/tunnels",dict(t,**invalid),"PUT",400)
    def closed():
        with socket.socket() as sock:
            return sock.connect_ex(("127.0.0.1",25811))!=0
    t=call("/tunnels",dict(t,enabled=False),"PUT")
    wait(closed)
    t=call("/tunnels",dict(t,enabled=True,name="updated",transport="wss",maps=[dict(listen=25811,target=25517,udp=False)]),"PUT")
    wait(connected)
    wait(data_ok)
    print("PASS Gozar stop, re-enable, edit name, switch to WSS and change target",flush=True)
    t=call("/tunnels",dict(t,maps=[dict(listen=25811,target=25518,udp=False)]),"PUT")
    wait(lambda:any(r["status"]=="denied" for peer in call("/tunnels")["peers"] for r in peer["reports"]))
    print("PASS extra target without local authorization denied",flush=True)
    call("/tunnels/"+t["id"],method="DELETE",code=204)
    wait(closed)
    agent.terminate()
    agent.wait(5)
    controller(a)
    time.sleep(9)
    assert not call("/tunnels")["tunnels"] and closed()
    print("PASS deletion survives restart",flush=True)

    hand=sp.Popen([binary,"create","--standalone","--dir",a,"--save-only","--name","old",
                    "--endpoint","127.0.0.1:25810","--map","25811:25512","--transport","h2"],stdout=sp.PIPE)
    children.append(hand)
    raw=hand.stdout.readline()
    assert raw.startswith(b"thehole://")
    execute(b,"addtunnel","--standalone","--save-only","--yes",data=raw)
    assert hand.wait(10)==0
    assert not call("/tunnels")["tunnels"]
    for folder in (a,b):
        old=folder/"old.json"
        previous=old.read_bytes()
        execute(folder,"adopt","old","--yes")
        assert next(folder.glob("old.*.bak")).read_bytes()==previous
        assert json.loads(old.read_bytes())["managed"]
        execute(folder,"adopt","old","--yes",success=False)
    wait(connected,45)
    wait(data_ok)
    assert len(call("/tunnels")["cli"])==1
    print("PASS standalone opt-out, two-sided adoption, private backup and HTTP after adoption",flush=True)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        servers=[]
        try:
            for port in (25512,25517):
                server=http.server.ThreadingHTTPServer(("127.0.0.1",port),Echo)
                threading.Thread(target=server.serve_forever,daemon=True).start()
                servers.append(server)
            setup(Path(folder))
        finally:
            for p in reversed(children):
                if p.poll() is None:
                    p.terminate()
                    p.wait(8)
            for server in servers:
                server.shutdown()
                server.server_close()
