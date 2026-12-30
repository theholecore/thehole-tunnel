import os
import shutil
import pathlib
import subprocess
import time
from panel import call, wait


def verify(t,folder,first,second,connected,data_ok):
    tid=t["id"]
    path="/tunnels/"+tid+"/quality"
    def health():
        return call("/tunnels")["insights"][tid]
    def configure(action,code=200,**body):
        return call(path,dict(action=action,revision=t["revision"],**body),"POST",code)
    limits=dict(every=1,min_kbps=1000000000,max_cpu=85,max_rss=1,max_ms=350)
    configure("limits",400,limits=dict(limits,every=2))
    configure("limits",limits=limits)
    wait(lambda:len(call(path))>=1,40)
    assert {"speed","memory"}<=set(health()["alerts"])
    configure("limits",limits=dict(limits,every=0))
    print("PASS idle schedule, saved history and threshold alerts",flush=True)
    draft=dict(name="imported",enabled=False,ingress=first,exit=second,reverse=True,transport="auto",endpoints=["127.0.0.1:25611"],maps=[dict(listen=25612,target=25613,udp=False)])
    call("/tunnels/import",[draft,draft],"POST",409)
    assert len(call("/tunnels")["tunnels"])==1
    tagged=call("/tunnels/import",[draft,dict(draft,name="another",endpoints=["127.0.0.1:25621"],maps=[dict(listen=25622,target=25623,udp=False)])],"POST")
    assert len(tagged)==2 and not any(x["enabled"] for x in tagged)
    for x in tagged:
        call("/tunnels/"+x["id"],method="DELETE",code=204)
    print("PASS atomic disabled batch, conflict and deletion",flush=True)
    if os.getenv("THT_SLOTS"):
        store=pathlib.Path(os.environ["THT_SLOTS"])
        helper=store/"tht.release"
        tools=folder/"fake"
        tools.mkdir()
        (tools/"systemctl").symlink_to(shutil.which("true"))
        env=dict(os.environ,PATH=str(tools)+":"+os.environ["PATH"])
        def tick():
            subprocess.run([helper,"rollout","--dir",folder/"iran"],env=env,check=True)
            return call("/tunnels")["releases"][first]
        slot=tick()
        url="/tunnels/peers/"+first+"/release"
        call(url,dict(current=slot["current"],target="not-installed"),"POST",409)
        for tag in ["0.7.0","0.6.0","0.7.0"]:
            call(url,dict(current=slot["current"],target=tag),"POST")
            slot=tick()
            assert slot["current"]==tag and slot["result"]=="applied"
            assert tag in subprocess.check_output([store/"tht","--version"],text=True)
        print("PASS real binary switch 0.6 -> 0.7 -> 0.6 -> 0.7, simulated service manager",flush=True)
    configure("survey")
    configure("cancel")
    wait(connected)
    wait(data_ok)
    configure("survey")
    deadline=time.monotonic()+460
    while time.monotonic()<deadline:
        state=health()
        if not state["trial"]:
            break
        time.sleep(4)
    assert state["outcome"]=="selected",state["outcome"]
    samples=call(path)
    assert sum(x["survey"] for x in samples)>=18
    wait(connected)
    wait(data_ok)
    print("PASS cancel and multi-mode survey, selected",state["winner"],len(samples),flush=True)
