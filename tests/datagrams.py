import asyncio
import json
import os
import pathlib
import socket
import tempfile

from smoke import Echo, binary, stop


async def run(mode,base):
    loop=asyncio.get_running_loop()
    service,_=await loop.create_datagram_endpoint(Echo,local_addr=("127.0.0.1",base+2))
    peers=[]
    with tempfile.TemporaryDirectory() as root:
        async def launch(*args):
            return await asyncio.create_subprocess_exec(binary,*args,cwd=root,stdout=asyncio.subprocess.DEVNULL)
        try:
            setup=await launch("pair","--transport",mode,"--endpoint",f"127.0.0.1:{base}",
                               "--map",f"udp:{base+1}:{base+2}")
            assert await setup.wait()==0
            if mode=="auto":
                file=pathlib.Path(root)/"ingress.json"
                cfg=json.loads(file.read_text())
                cfg["plan"]["transport"]="h2"
                file.write_text(json.dumps(cfg))
            peers.append(await launch("run","ingress.json","--lean"))
            await asyncio.sleep(.2)
            peers.append(await launch("run","exit.json"))
            async def session():
                with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
                    sock.setblocking(False)
                    sock.connect(("127.0.0.1",base+1))
                    for _ in range(40):
                        try:
                            await loop.sock_sendall(sock,b"check")
                            if await asyncio.wait_for(loop.sock_recv(sock,2048),.2)==b"check":
                                break
                        except (OSError,TimeoutError):
                            pass
                        await asyncio.sleep(.1)
                    else:
                        raise AssertionError("UDP link unavailable")
                    await loop.sock_sendall(sock,os.urandom(1151))
                    for size in (1,1000,3,1150,80,251,11):
                        data=os.urandom(size)
                        await loop.sock_sendall(sock,data)
                        assert await asyncio.wait_for(loop.sock_recv(sock,2048),3)==data
            await asyncio.gather(*(session() for _ in range(6)))
            print("PASS",mode,"UDP-only, 6 local peers, size validation and reply isolation",flush=True)
        finally:
            for peer in peers:
                await stop(peer)
            service.close()


async def main():
    for i,mode in enumerate(("h2","wss","quic","auto")):
        await run(mode,int(os.environ.get("THT_UDP_TEST_PORT","24610"))+i*10)


if __name__=="__main__":
    asyncio.run(main())
