"""Loopback quick-setup checks using separate private host and peer directories."""
import asyncio
import base64
import json
import os
from pathlib import Path
import stat
import sys
import tempfile

from smoke import echo, ready, stop, tcp

primary = str(Path(sys.argv[1]).resolve())
second = str(Path(sys.argv[2]).resolve()) if len(sys.argv)>2 else primary


async def launch(binary, root, *args):
    return await asyncio.create_subprocess_exec(binary, *args, cwd=root,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE, stdin=asyncio.subprocess.PIPE)


async def finish(proc, data=b"", success=True):
    out, err = await asyncio.wait_for(proc.communicate(data), 12)
    if (proc.returncode == 0) != success:
        raise AssertionError((proc.returncode,err.decode()[-800:]))
    return out, err


async def test(mode, direct, base):
    service = await asyncio.start_server(echo,"127.0.0.1",base+2)
    with tempfile.TemporaryDirectory() as root:
        a,b = [Path(root)/side for side in ("first", "second")]
        a.mkdir()
        b.mkdir()
        args = ["create","--endpoint",f"127.0.0.1:{base}","--map",f"{base+1}:{base+2}",
                "--name","lab","--transport",mode,"--dir","profiles","--lean","--limit","64"]
        if direct:
            args.append("--direct")
        p = await launch(primary,a,*args)
        processes=[p]
        try:
            raw=(await asyncio.wait_for(p.stdout.readline(),8)).strip()
            if not raw:
                raise RuntimeError((await p.stderr.read()).decode())
            assert raw.startswith(b"thehole://v1/") and len(raw)<170
            assert not (a/"profiles/lab.json").exists()
            if mode=="h2" and not direct:
                h,payload=raw.rsplit(b"/",1)
                for pos in (0,32):
                    blob=bytearray(base64.urlsafe_b64decode(payload))
                    blob[pos]^=1
                    altered=h+b"/"+base64.urlsafe_b64encode(blob)
                    bad=await launch(second,b,"join","--dir","profiles","--yes")
                    _,logs=await finish(bad,altered+b"\n",False)
                    assert altered not in logs and not (b/"profiles/lab.json").exists()
                cancel=await launch(second,b,"addtunnel","--dir","profiles")
                await finish(cancel,raw+b"\nn\n",False)
                assert not (b/"profiles/lab.json").exists()
                print("PASS wrong certificate pin, wrong invitation and cancelled preview",flush=True)
            opts=["addtunnel","--dir","profiles","--name","peer"]
            if direct:
                opts.extend([raw.decode(),"--yes"])
            q=await launch(second,b,*opts)
            processes.append(q)
            if not direct:
                q.stdin.write(raw+b"\ny\n")
                await q.stdin.drain()
            for proc in (p,q):
                line=await asyncio.wait_for(proc.stdout.readline(),8)
                if not line:
                    raise RuntimeError((await proc.stderr.read()).decode())
            await ready(base+1)
            await asyncio.wait_for(tcp(base+1, 2**20),8)
            files=[a/"profiles/lab.json",b/"profiles/peer.json"]
            x,y=[json.loads(path.read_bytes()) for path in files]
            assert x["identity"]["cert"]==y["plan"]["peer_cert"]
            assert y["identity"]["cert"]==x["plan"]["peer_cert"]
            assert x["identity"]["key"]!=y["identity"]["key"]
            assert x["runtime"]=={"lean":True,"limit":64}
            assert all(stat.S_IMODE(path.stat().st_mode)==0o600 for path in files)
            assert all(stat.S_IMODE(path.parent.stat().st_mode)==0o700 for path in files)
            assert all(raw not in path.read_bytes() for path in files)
            assert all(not list(path.parent.glob("*.pending")) for path in files)
            check=await launch(second,b,"status","peer","--dir","profiles")
            out,err=await finish(check)
            assert b"peer" in out and raw not in out+err and y["identity"]["key"].encode() not in out+err
            other=await launch(second,b,"addtunnel","--dir","profiles","--yes","--name","duplicate")
            _,err=await finish(other,raw+b"\n",False)
            assert not (b/"profiles/duplicate.json").exists() and raw not in err
            await tcp(base+1)
            await finish(await launch(primary,a,*args),success=False)
            await tcp(base+1)
            print("PASS",mode,"direct" if direct else "reverse","transfer, private keys, duplicate rejection and replay rejection",flush=True)
        finally:
            for proc in processes:
                await stop(proc)
            service.close()
            await service.wait_closed()


async def main():
    for i,mode in enumerate(("h2","wss","quic","auto")):
        for j,direct in enumerate((False,True)):
            await asyncio.wait_for(test(mode,direct,25110+i*20+j*10),50)
    with tempfile.TemporaryDirectory() as root:
        p=await launch(primary,root,"create","--dir","private","--endpoint","127.0.0.1:25210",
                       "--map","8000","--ttl","1","--save-only")
        raw,err=await finish(p,success=False)
        assert raw.startswith(b"thehole://") and not list((Path(root)/"private").iterdir())
        await finish(await launch(second,root,"join","--yes","--dir","other"),raw,False)
        print("PASS expiration without saving credentials",flush=True)


if __name__=="__main__":
    asyncio.run(main())
