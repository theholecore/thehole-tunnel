import os
import asyncio
import json
import pathlib
import signal
import tempfile
from smoke import binary, stop


async def serve(port, tag):
    async def echo(r,w):
        try:
            while data:=await r.read(4096):
                w.write(tag+data)
                await w.drain()
        finally:
            w.close()
    return await asyncio.start_server(echo,"127.0.0.1",port)


async def check(r,w):
    w.write(b"x")
    await w.drain()
    result=await asyncio.wait_for(r.readexactly(2),3)
    assert result[1:]==b"x"
    return result[:1]


async def test(mode, base):
    primary=await serve(base+2,b"A")
    backup=await serve(base+3,b"B")
    with tempfile.TemporaryDirectory() as d:
        async def spawn(*args):
            return await asyncio.create_subprocess_exec(binary, *(["--lean"] if os.getenv("TUNNEL_LEAN")=="1" else []),*args,cwd=d)
        opts=["pair","--transport",mode,"--endpoint",f"127.0.0.1:{base}",
              "--map",f"tcp:{base+1}:{base+2},{base+3}"]
        assert await (await spawn(*opts)).wait()==0
        a=await spawn("run","ingress.json")
        await asyncio.sleep(.2)
        b=await spawn("run","exit.json")
        async def open_socket():
            return await asyncio.open_connection("127.0.0.1",base+1)
        async def single():
            r,w=await open_socket()
            try:
                return await check(r,w)
            finally:
                w.close()
        async def apply(plan):
            path.write_text(json.dumps(plan))
            b.send_signal(signal.SIGHUP)
            await asyncio.sleep(.3)
        try:
            for _ in range(100):
                try:
                    r,w=await open_socket()
                    break
                except ConnectionRefusedError:
                    await asyncio.sleep(.05)
            else:
                raise RuntimeError("no tunnel")
            assert await check(r,w)==b"A"
            primary.close()
            assert await single()==b"B"
            primary=await serve(base+2,b"A")
            assert await single()==b"B"
            await asyncio.sleep(5.1)
            assert await single()==b"A"
            path=pathlib.Path(d)/"exit.json"
            plan=json.loads(path.read_text())
            m=plan["plan"]["maps"][0]
            m["balance"]=True
            await apply(plan)
            assert [await single() for _ in range(4)]==[b"A",b"B"]*2
            m["target"]=base+3
            await apply(plan)
            assert [await single() for _ in range(2)]==[b"A",b"B"]
            m.update(backups=[],balance=False)
            await apply(plan)
            assert await single()==b"B"
            assert await check(r,w)==b"A"
            w.close()
            print("PASS",mode,"failover, recovery, round robin, invalid reload, session continuity",flush=True)
        finally:
            await stop(a)
            await stop(b)
            primary.close()
            backup.close()


async def main():
    await asyncio.wait_for(test("h2",23010),25)
    await asyncio.wait_for(test("quic",23020),25)
    await asyncio.wait_for(test("wss",23030),25)


asyncio.run(main())
