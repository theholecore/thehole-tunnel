import asyncio
import os
import pathlib
import sys
import tempfile
import time

binary = str(pathlib.Path(sys.argv[1]).resolve())


class Echo(asyncio.DatagramProtocol):
    def connection_made(self, transport):
        self.transport = transport

    def datagram_received(self, data, addr):
        self.transport.sendto(data, addr)


async def echo(reader, writer):
    try:
        while chunk := await reader.read(65536):
            writer.write(chunk)
            await writer.drain()
    finally:
        writer.close()


async def tcp(port, size=8192):
    r, w = await asyncio.open_connection("127.0.0.1", port)
    try:
        data = os.urandom(size)
        w.write(data)
        w.write_eof()
        result = await r.readexactly(size)
        assert result == data
        assert await r.read(1) == b""
    finally:
        w.close()


async def ready(port, seconds=15):
    until = time.monotonic() + seconds
    while True:
        try:
            await asyncio.wait_for(tcp(port), 2)
            return
        except (OSError, EOFError, TimeoutError):
            if time.monotonic() > until:
                raise
            await asyncio.sleep(.15)


async def stop(p):
    if p.returncode is None:
        p.terminate()
    await p.wait()


async def run(mode, direct, base):
    loop = asyncio.get_running_loop()
    service = await asyncio.start_server(echo, "127.0.0.1", base+2)
    udp, _ = await loop.create_datagram_endpoint(Echo, local_addr=("127.0.0.1",base+2))
    with tempfile.TemporaryDirectory() as d:
        async def spawn(*args):
            return await asyncio.create_subprocess_exec(binary, *(["--lean"] if os.getenv("TUNNEL_LEAN")=="1" else []), *args, cwd=d)
        opts = ["pair","--transport",mode,"--endpoint",f"127.0.0.1:{base}","--map",f"tcp:{base+1}:{base+2}","--map",f"tcp:{base+3}:{base+2}"]
        if direct:
            opts.append("--direct")
        if mode in ("quic","auto","h2","wss"):
            opts += ["--map",f"udp:{base+1}:{base+2}"]
        assert await (await spawn(*opts)).wait() == 0
        assert await (await spawn("check","ingress.json")).wait() == 0
        first, second = ("exit.json","ingress.json") if direct else ("ingress.json","exit.json")
        a = await spawn("run",first)
        await asyncio.sleep(.2)
        b = await spawn("run",second)
        try:
            await ready(base+1)
            await asyncio.wait_for(asyncio.gather(*(tcp(base+1+2*(i%2),262144) for i in range(24))),20)
            if mode in ("quic","auto","h2","wss"):
                import socket
                with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
                    sock.setblocking(False)
                    sock.connect(("127.0.0.1",base+1))
                    data=os.urandom(1150)
                    await loop.sock_sendall(sock,data)
                    assert await asyncio.wait_for(loop.sock_recv(sock,2048),3)==data
            if mode=="h2" and not direct:
                await stop(b)
                await asyncio.sleep(.5)
                b=await spawn("run",second)
                await ready(base+1)
            print("PASS",mode, "direct" if direct else "reverse",flush=True)
        finally:
            await stop(a)
            await stop(b)
            service.close()
            udp.close()


async def main():
    for index,(mode,direct) in enumerate([("h2",False),("quic",True),("quic",False),("h2",True),("auto",False),("wss",False),("wss",True),("tcp",False),("tcp",True),("tcpmux",False),("tcpmux",True)]):
        await run(mode,direct,21230+index*10)


if __name__=="__main__":
    asyncio.run(main())
