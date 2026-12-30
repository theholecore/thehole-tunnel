"""Test old standalone single-target files, mixed modes and address selection on loopback."""
import asyncio
import json
import pathlib
import sys
import tempfile

from smoke import echo, ready, stop, tcp


async def run(mode, old, new, lean_first):
    base = 23230
    service = await asyncio.start_server(echo, "127.0.0.1", base+2)
    with tempfile.TemporaryDirectory() as folder:
        async def launch(binary, *params):
            return await asyncio.create_subprocess_exec(binary, *params, cwd=folder,
                                                        stdout=asyncio.subprocess.DEVNULL)

        procs = []
        try:
            setup = await launch(old, "pair", "--endpoint", f"127.0.0.1:{base}",
                                 "--transport", mode, "--map", f"tcp:{base+1}:{base+2}")
            if await setup.wait() != 0:
                raise RuntimeError("configuration failed")
            path = pathlib.Path(folder) / "exit.json"
            if mode == "h2":
                cfg = json.loads(path.read_text())
                cfg["plan"]["endpoints"].insert(0, f"127.0.0.2:{base}")
                path.write_text(json.dumps(cfg))
            for filename in ["ingress.json", "exit.json"]:
                check = await launch(new, "check", filename)
                if await check.wait() != 0:
                    raise RuntimeError("old configuration rejected")
            if lean_first:
                procs.append(await launch(new, "run", "ingress.json", "--lean"))
            else:
                procs.append(await launch(old, "run", "ingress.json"))
            await asyncio.sleep(.2)
            procs.append(await launch(new, "run", "exit.json"))
            await ready(base+1)
            await asyncio.wait_for(tcp(base+1, 2**20), 8)
            print("PASS", mode, "lean + normal" if lean_first else "previous ingress + current exit",
                  "second IP" if mode == "h2" else "primary IP", flush=True)
        finally:
            for process in procs:
                await stop(process)
            service.close()
            await service.wait_closed()


async def main():
    old, new = [str(pathlib.Path(f).resolve()) for f in sys.argv[1:]]
    for mode in ("h2", "quic"):
        for lean_first in (True, False):
            await run(mode, old, new, lean_first)


if __name__ == "__main__":
    asyncio.run(main())
