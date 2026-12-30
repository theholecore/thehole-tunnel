"""One private, two-process trial per isolated Linux network namespace."""
import asyncio as a
import json
import os
from pathlib import Path
import secrets
import statistics
import subprocess as sp
import sys
import time

mode,profile=sys.argv[1:3]
transport=mode.split('-')[1]
is_bp=mode.startswith("bp-")
lean=mode.endswith("-lean")
port=28201
addr="127.0.0.2:28200"
remote="127.0.0.1"
now=time.perf_counter
clock=os.sysconf("SC_CLK_TCK")
data=[os.urandom(65536) for _ in range(8)]
children=[]
args=[]
async def echo(r,w):
    try:
        while b:=await r.read(65536):
            w.write(b)
            await w.drain()
    except (OSError,ConnectionError):
        pass
    finally:
        w.close()

def run(s):
    sp.run(s.split(),check=True,stdout=sp.DEVNULL)

def shape():
    if profile not in ('delay','loss','soak'):return
    run("ip link set lo mtu 1500")
    run("ethtool -K lo tso off gso off gro off")
    run("tc qdisc add dev lo root handle 1: prio bands 3 priomap "+"0 "*16)
    loss=" loss 0.1% seed 9231" if profile!='delay' else ""
    run("tc qdisc add dev lo parent 1:3 handle 30: netem limit 8192 delay 40ms"+loss)
    for i,side in enumerate(('sport','dport')):
        run(f"tc filter add dev lo protocol ip parent 1:0 prio {i+1} u32 match ip {side} 28200 0xffff flowid 1:3")

def config():
    if is_bp:
        token=secrets.token_hex(32)
        for side in ['server','client']:
            name=f"{side}.toml"
            text=f'[{side}]\ntransport="{transport}"\ntoken="{token}"\nlog_level="warn"\n'
            if side=='server':
                text+=f'bind_addr="{addr}"\nports=["{port}=28202"]\n'
            else:
                text+=f'remote_addr="{addr}"\n'
            Path(name).write_text(text)
            sp.run(['backpack','check','-c',name],check=True,stdout=sp.DEVNULL)
            args.append(['backpack','-c',name])
    else:
        run(f'tht pair --endpoint {addr} --transport {transport} --map tcp:{port}:28202'+(" --pool 8" if mode.endswith("-pool") else ""))
        for side in ['ingress','exit']:
            args.append(['tht','run',side+'.json']+(['--lean'] if lean else []))
def spawn(i):
    with open('log'+str(i),'ab') as log:
        proc=sp.Popen(args[i],stdin=sp.DEVNULL,stdout=log,stderr=log)
    if i<len(children):children[i]=proc
    else:children.append(proc)
    return proc
def metrics():
    cpu=rss=fds=0
    for p in children:
        if p.poll() is not None:raise RuntimeError('engine stopped')
        path=Path(f"/proc/{p.pid}")
        cols=(path/"stat").read_text().split()
        rss+=int((path/"statm").read_text().split()[1])*os.sysconf('SC_PAGE_SIZE')
        cpu+=(int(cols[13])+int(cols[14]))/clock
        fds+=len(list((path/"fd").iterdir()))
    return (rss/2**20,cpu,fds)
async def opened():
    return await a.open_connection(remote,port)
async def send(r,w,n=96):
    block=os.urandom(n)
    w.write(block)
    await w.drain()
    received=await r.readexactly(len(block))
    if received!=block:raise ValueError('bad payload')
async def single(keep=False):
    r,w=await opened()
    try:await send(r,w)
    except BaseException:
        w.close()
        raise
    if keep:return (r,w)
    w.close()
async def ready(max_wait=20):
    end=now()+max_wait
    while now()<end:
        try:
            metrics()
            await a.wait_for(single(),2.0)
            return
        except (OSError,EOFError,TimeoutError):await a.sleep(.08)
    raise RuntimeError('tunnel failed readiness test')
async def bulk(i,mib):
    r,w=await opened()
    block=data[i]
    try:
        for _ in range(mib):
            for _ in range(16):
                w.write(block)
            await w.drain()
            for _ in range(16):
                if await r.readexactly(65536)!=block:raise ValueError('payload mismatch')
    finally:
        w.close()
async def runbench(result):
    await a.sleep(.25)
    result["base_mib"]=round(metrics()[0],2)
    if profile=='short':
        await a.wait_for(a.gather(*(bulk(i,1) for i in range(8))),10)
        return
    if profile=='soak':
        start=now()
        deadline=start+int(sys.argv[3])
        result.update(good=0,failures=0,max_mib=0)
        pairs=await a.gather(*(single(True) for _ in range(8)))
        try:
            while now()<deadline:
                async def ping(i):
                    try:
                        await a.wait_for(send(*pairs[i],n=8192),3)
                        result['good']+=1
                    except (OSError,EOFError,TimeoutError):
                        result['failures']+=1
                        pairs[i][1].close()
                        pairs[i]=await a.wait_for(single(True),4)
                await a.gather(*(ping(i) for i in range(8)))
                result['max_mib']=round(max(result['max_mib'],metrics()[0]),2)
                await a.sleep(.25)
        finally:
            for _,w in pairs:w.close()
        result.update(duration_s=round(now()-start,1),end_mib=round(metrics()[0],2))
        return
    count=16 if profile=="clean" else 4
    rounds=5 if profile=="clean" else 3
    await a.wait_for(a.gather(*(bulk(i,1) for i in range(8))),18)
    peak=metrics()[0]
    values=[]
    cost=[]
    for _ in range(rounds):
        cpu1=metrics()[1]
        start=now()
        batch=a.gather(*(bulk(i,count) for i in range(8)))
        async def sample():
            nonlocal peak
            while not batch.done():
                peak=max(peak,metrics()[0])
                await a.sleep(.015)
        sampler=a.create_task(sample())
        try:
            await a.wait_for(batch,45)
            elapsed=now()-start
            cur=metrics()
            peak=max(peak,cur[0])
            values.append(round(count*8*2**20*8/elapsed/1e6,2))
            cost.append(round((cur[1]-cpu1)*1024/(count*8),3))
        finally:
            await sampler
        await a.sleep(.15)
    result.update(mib_per_round=count*8,rates_mbps=values,median_mbps=round(statistics.median(values),2),cpu_s_per_gib=cost,mean_cpu_s_per_gib=round(statistics.mean(cost),3),peak_mib=round(peak,2))
    delays=[]
    for i in range(12):
        start=now()
        await a.wait_for(single(),5)
        delays.append((now()-start)*1000)
    result['new_session_ms']=round(statistics.median(delays),2)
    pairs=[]
    for _ in range(8):
        pairs.extend(await a.wait_for(a.gather(*(single(True) for i in range(8))),10))
    await a.sleep(.5)
    result["idle64_mib"]=round(metrics()[0],2)
    result["idle64_fds"]=metrics()[2]
    await a.wait_for(a.gather(*(send(r,w) for r,w in pairs)),10)
    for _,w in pairs:w.close()
    await a.sleep(.3)
    result["recovery_ms"]=[]
    for _ in range(3):
        children[1].kill()
        children[1].wait(timeout=4)
        await a.sleep(.7)
        start=now()
        spawn(1)
        await ready(25)
        result["recovery_ms"].append(round((now()-start)*1000,1))
        await a.sleep(.5)
async def main():
    os.umask(0o077)
    if not os.path.samefile(__file__, "/lab/compare.py") or os.getcwd() != "/tmp" or os.getenv("THT_LAB") != "isolated":
        raise RuntimeError("Run via scripts/isolated_compare.sh in a private namespace")
    shape()
    config()
    server=await a.start_server(echo,remote,28202)
    result=dict(mode=mode,profile=profile,ok=False)
    try:
        t=now()
        spawn(0)
        await a.sleep(.18)
        spawn(1)
        await ready()
        result['startup_ms']=round((now()-t)*1000,1)
        await runbench(result)
        if profile in ('delay','loss','soak'):
            stats=json.loads(sp.check_output(['tc','-j','-s','qdisc','show','dev','lo']))
            stats=next(q for q in stats if q["kind"]=="netem")
            result['netem_packets']=stats['packets']
            result['netem_drops']=stats['drops']
            assert stats['packets']>0
        result['ok']=True
    except Exception as e:
        result['failure']=type(e).__name__
        if profile in ('delay','loss','soak'):
            stats=json.loads(sp.check_output(['tc','-j','-s','qdisc','show','dev','lo']))
            stats=next(q for q in stats if q["kind"]=="netem")
            result['netem_packets']=stats['packets']
            result['netem_drops']=stats['drops']
        for i in range(2):
            f=Path('log'+str(i))
            if f.exists():print(f.read_text(errors='replace')[-420:],file=sys.stderr)
        raise
    finally:
        for p in children:
            if p.poll() is None:p.terminate()
        for p in children:
            try:p.wait(2)
            except sp.TimeoutExpired:p.kill();p.wait()
        server.close()
        print(json.dumps(result),flush=True)
a.run(main())
