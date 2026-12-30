import os
import asyncio
import pathlib
import tempfile
import json
from smoke import binary, echo, ready, stop


async def test():
    service=await asyncio.start_server(echo,"127.0.0.1",22272)
    with tempfile.TemporaryDirectory() as d:
        async def spawn(*args):
            return await asyncio.create_subprocess_exec(binary, *(["--lean"] if os.getenv("TUNNEL_LEAN")=="1" else []),*args,cwd=d)
        opts=["pair","--endpoint","127.0.0.1:22270","--map","tcp:22271:22272"]
        assert await (await spawn(*opts)).wait()==0
        assert await (await spawn(*opts,"--out","other")).wait()==0
        assert await (await spawn(*opts)).wait()!=0
        def read(name):
            return json.loads((pathlib.Path(d)/name).read_text())
        def put(name,data):
            (pathlib.Path(d)/name).write_text(json.dumps(data))
        entry=read("ingress.json")
        entry["plan"]["transport"]="h2"
        put("ingress.json",entry)
        bad=read("exit.json")
        bad["identity"]=read("other/exit.json")["identity"]
        bad["plan"]["transport"]="h2"
        put("bad.json",bad)
        a=await spawn("run","ingress.json")
        b=await spawn("run","bad.json")
        try:
            await asyncio.sleep(2)
            try:
                await asyncio.open_connection("127.0.0.1",22271)
            except OSError:
                print("PASS unknown peer rejected",flush=True)
            else:
                raise AssertionError("unapproved peer connected")
            await stop(b)
            b=await spawn("run","exit.json")
            await ready(22271)
            print("PASS auto client with H2 only listener",flush=True)
        finally:
            await stop(a)
            await stop(b)
            service.close()


asyncio.run(test())
