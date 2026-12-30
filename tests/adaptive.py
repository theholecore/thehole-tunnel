import asyncio
import json
import os
import pathlib
import tempfile

from smoke import binary, echo, stop, tcp


def links(port):
    suffix = f":{port:04X}"
    rows = pathlib.Path("/proc/net/tcp").read_text().splitlines()[1:]
    return sum(row[1].endswith(suffix) and row[3] == "01" for row in map(str.split, rows))


async def wait_for(port, count, seconds=10):
    deadline = asyncio.get_running_loop().time() + seconds
    while links(port) != count:
        if asyncio.get_running_loop().time() > deadline:
            raise TimeoutError((port, count, links(port)))
        await asyncio.sleep(.2)


async def run(mode, direct, port):
    async with await asyncio.start_server(echo, "127.0.0.1", port + 2):
        with tempfile.TemporaryDirectory() as folder:
            async def spawn(*args):
                return await asyncio.create_subprocess_exec(binary, *args, cwd=folder, stdout=asyncio.subprocess.DEVNULL)

            config = await spawn("pair", "--endpoint", f"127.0.0.1:{port}", "--transport", mode,
                                 "--pool", "4", "--map", f"tcp:{port+1}:{port+2}", *(["--direct"] if direct else []))
            assert await config.wait() == 0
            first, second = ("exit.json", "ingress.json") if direct else ("ingress.json", "exit.json")
            server = await spawn("run", first)
            peers = []
            client = None
            try:
                await asyncio.sleep(.2)
                client = await spawn("run", second)
                await wait_for(port, 2)
                await asyncio.sleep(.25)
                for _ in range(6):
                    reader, writer = await asyncio.open_connection("127.0.0.1", port + 1)
                    peers.append((reader, writer))
                    writer.write(b"open")
                    assert await asyncio.wait_for(reader.readexactly(4), 5) == b"open"
                target = 4 + (len(peers) if mode == "tcp" else 0)
                await wait_for(port, target)
                await asyncio.sleep(2.5)
                assert links(port) == target
                for reader, writer in peers:
                    data = os.urandom(65536)
                    writer.write(data)
                    writer.write_eof()
                    assert await asyncio.wait_for(reader.readexactly(len(data)), 5) == data
                    assert await asyncio.wait_for(reader.read(1), 5) == b""
                    writer.close()
                await wait_for(port, 2, 45)
                await asyncio.wait_for(tcp(port + 1, 131072), 5)
                print(json.dumps(dict(mode=mode, direct=direct, warm=2, loaded=target, idle=2, verified=True)), flush=True)
            finally:
                for _, writer in peers:
                    writer.close()
                if client:
                    await stop(client)
                await stop(server)


async def main():
    variants = [(m, d) for m in ("tcp", "tcpmux", "h2", "wss") for d in (False, True)]
    await asyncio.gather(*(run(m, d, 26230 + i * 10) for i, (m, d) in enumerate(variants)))


if __name__ == "__main__":
    asyncio.run(main())
