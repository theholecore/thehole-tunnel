import asyncio
import json
import tempfile
import time
from pathlib import Path

from smoke import binary, echo, ready, stop, tcp


async def run(mode, port):
    with tempfile.TemporaryDirectory() as root:
        base=Path(root)
        service=await asyncio.start_server(echo,"127.0.0.1",port+2)
        async def launch(*args):
            return await asyncio.create_subprocess_exec(binary,*args,cwd=base,stdout=asyncio.subprocess.DEVNULL,stderr=asyncio.subprocess.DEVNULL)
        args=["pair","--transport",mode,"--endpoint",f"127.0.0.1:{port}","--map",f"tcp:{port+1}:{port+2}"]
        if mode!="quic":
            args.extend(["--pool","4"])
        assert await (await launch(*args)).wait()==0
        names=["ingress.json","exit.json"]
        processes=[]
        try:
            for name in names:
                processes.append(await launch("run",name))
                await asyncio.sleep(.2)
            await ready(port+1)
            if mode=="quic":
                bad=base/"other"
                assert await (await launch(*args,"--out",str(bad))).wait()==0
                plan=json.loads((base/names[1]).read_text())
                plan["identity"]=json.loads((bad/names[1]).read_text())["identity"]
                (base/"untrusted.json").write_text(json.dumps(plan))
                untrusted=await launch("run","untrusted.json")
                try:
                    for _ in range(10):
                        await asyncio.wait_for(tcp(port+1),2)
                        await asyncio.sleep(.1)
                finally:
                    await stop(untrusted)
                print("PASS untrusted QUIC reconnect did not interrupt authenticated traffic",flush=True)
            async def ping():
                while True:
                    try:
                        await asyncio.wait_for(tcp(port+1),.7)
                        return
                    except (TimeoutError,OSError,EOFError):
                        await asyncio.sleep(.05)
            for i in [1,1,1,0]:
                processes[i].kill()
                await processes[i].wait()
                await asyncio.sleep(.4)
                start=time.monotonic()
                processes[i]=await launch("run",names[i])
                await asyncio.wait_for(ping(),20 if i==0 else 5)
                await asyncio.wait_for(asyncio.gather(*(tcp(port+1,131072) for _ in range(8))),8)
                print("PASS",mode,names[i],round(time.monotonic()-start,3),flush=True)
        finally:
            for proc in processes:
                await stop(proc)
            service.close()
            await service.wait_closed()


async def main():
    await asyncio.gather(*(run(mode,24950+i*10) for i,mode in enumerate(("quic","tcp","tcpmux","wss","h2"))))


if __name__=="__main__":
    asyncio.run(main())
