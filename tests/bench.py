import asyncio
import json
import pathlib
import tempfile
import time
import statistics
import os
from smoke import binary, echo, ready, stop


def sample(proc):
    root=pathlib.Path("/proc")/str(proc.pid)
    fields=(root/"stat").read_text().split()
    rss=int((root/"statm").read_text().split()[1])*os.sysconf("SC_PAGE_SIZE")
    cpu=(int(fields[13])+int(fields[14]))/os.sysconf("SC_CLK_TCK")
    return rss, cpu


async def flow(port):
    r,w=await asyncio.open_connection("127.0.0.1",port)
    block=os.urandom(65536)
    try:
        for _ in range(256):
            w.write(block)
            await w.drain()
            if await r.readexactly(len(block))!=block:
                raise RuntimeError("payload mismatch")
    finally:
        w.close()


async def bench(mode,base):
    service=await asyncio.start_server(echo,"127.0.0.1",base+2)
    procs=[]
    with tempfile.TemporaryDirectory() as d:
        async def spawn(*args):
            return await asyncio.create_subprocess_exec(binary, *(["--lean"] if os.getenv("TUNNEL_LEAN")=="1" else []),*args,cwd=d,stdout=asyncio.subprocess.DEVNULL)
        try:
            if mode!="baseline":
                assert await (await spawn("pair","--transport",mode,"--endpoint",f"127.0.0.1:{base}","--map",f"tcp:{base+1}:{base+2}")).wait()==0
                for name in ("ingress.json","exit.json"):
                    procs.append(await spawn("run",name))
                    await asyncio.sleep(.2)
            port=base+(2 if mode=="baseline" else 1)
            await ready(port)
            before=[sample(p) for p in procs]
            peak=[row[0] for row in before]
            start=time.perf_counter()
            times=[]
            for _ in range(3):
                begin=time.perf_counter()
                batch=asyncio.gather(*(flow(port) for _ in range(8)))
                while not batch.done():
                    for i,p in enumerate(procs):
                        peak[i]=max(peak[i],sample(p)[0])
                    await asyncio.sleep(.01)
                await batch
                times.append(time.perf_counter()-begin)
            elapsed=time.perf_counter()-start
            cpu=[round((sample(p)[1]-before[i][1])/elapsed*100,1) for i,p in enumerate(procs)]
            rates=[round((128*2**20*8)/t/1e6,1) for t in times]
            print(json.dumps(dict(mode=mode,one_way_mbps=rates,median=statistics.median(rates),idle_mib=[round(v[0]/2**20,2) for v in before],peak_mib=[round(v/2**20,2) for v in peak],cpu_percent_one_core=cpu)),flush=True)
        finally:
            for p in procs:
                await stop(p)
            service.close()


async def main():
    for i,mode in enumerate(os.getenv("BENCH_MODES","baseline,h2,quic").split(",")):
        assert mode in ("baseline","h2","quic","wss")
        await asyncio.wait_for(bench(mode,22210+i*10),90)


if __name__ == "__main__":
    asyncio.run(main())
