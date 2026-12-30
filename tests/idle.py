import asyncio
import json
import os
import sys
import pathlib
import tempfile
import time
from smoke import binary, ready, stop, echo


def rss(p):
    rows = (pathlib.Path("/proc")/str(p.pid)/"status").read_text().splitlines()
    return int(next(v for v in rows if v.startswith("VmRSS:")).split()[1])


async def run(mode, port):
    server = await asyncio.start_server(echo, "127.0.0.1", port+2, backlog=512)
    with tempfile.TemporaryDirectory() as d:
        async def spawn(*args):
            return await asyncio.create_subprocess_exec(binary, *(["--lean"] if os.getenv("TUNNEL_LEAN")=="1" else []), *args, cwd=d, stdout=asyncio.subprocess.DEVNULL)
        p = await spawn("pair","--transport",mode,"--endpoint",f"127.0.0.1:{port}","--map",f"tcp:{port+1}:{port+2}")
        assert await p.wait()==0
        if mode=="auto":
            file=pathlib.Path(d)/"ingress.json"
            entry=json.loads(file.read_text())
            entry["plan"]["transport"]="h2"
            file.write_text(json.dumps(entry))
        limit=os.environ.get("TEST_LIMIT","320")
        a=await spawn("run","ingress.json","--limit",limit)
        await asyncio.sleep(.2)
        start=time.monotonic()
        b=await spawn("run","exit.json","--limit",limit)
        held=[]
        try:
            await ready(port+1)
            elapsed=time.monotonic()-start
            if mode=="auto":
                print(json.dumps(dict(mode=mode,h2_fallback_s=round(elapsed,3))),flush=True)
                return
            await asyncio.sleep(.4)
            before=[rss(p) for p in (a,b)]
            async def session():
                r,w=await asyncio.open_connection("127.0.0.1",port+1)
                w.write(b"ping")
                assert await r.readexactly(4)==b"ping"
                return r,w
            for _ in range(16):
                print(mode,len(held),file=sys.stderr)
                held.extend(await asyncio.wait_for(asyncio.gather(*(session() for _ in range(16))),10))
            await asyncio.sleep(1)
            after=[rss(p) for p in (a,b)]
            if len(held)==int(limit):
                r,w=await asyncio.open_connection("127.0.0.1",port+1)
                try:
                    w.write(b"over")
                    await w.drain()
                    assert await asyncio.wait_for(r.read(4),2)==b""
                except ConnectionResetError:
                    pass
                finally:
                    w.close()
            for r,w in held:
                w.write(b"test")
            for r,w in held:
                assert await asyncio.wait_for(r.readexactly(4),5)==b"test"
            print(json.dumps(dict(mode=mode,held=len(held),before_kib=before,after_kib=after,delta_kib=sum(after)-sum(before))),flush=True)
        finally:
            for _,w in held:
                w.close()
            await stop(a)
            await stop(b)
            server.close()
            await server.wait_closed()


async def main():
    for i,mode in enumerate(os.environ.get("MODES","h2,quic,auto").split(",")):
        await run(mode,22730+i*10)


asyncio.run(main())
