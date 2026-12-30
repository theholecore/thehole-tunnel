"""Loopback churn and idle resource sampling for a standalone Linux pair."""
import argparse
import asyncio
import json
import math
import os
import pathlib
import tempfile
import time

from smoke import binary, echo, ready, stop, tcp


def resources(process):
    if process.returncode is not None:
        raise RuntimeError(f"tunnel exited with status {process.returncode}")
    root = pathlib.Path("/proc") / str(process.pid)
    fields = (root / "status").read_text().splitlines()
    rss = int(next(line.split()[1] for line in fields if line.startswith("VmRSS:")))
    sockets = 0
    for descriptor in (root / "fd").iterdir():
        try:
            sockets += os.readlink(descriptor).startswith("socket:")
        except FileNotFoundError:
            continue
    return rss, sockets


async def run(args):
    port = args.port or {"h2": 23120, "quic": 23130, "wss": 23140,"tcp":23150,"tcpmux":23160}[args.mode]
    service = await asyncio.start_server(echo, "127.0.0.1", port + 2, backlog=512)
    with tempfile.TemporaryDirectory() as folder:
        async def launch(*params):
            options = ["--lean"] if args.lean else []
            return await asyncio.create_subprocess_exec(
                binary, *options, *params, cwd=folder, stdout=asyncio.subprocess.DEVNULL
            )

        processes = []
        try:
            setup = await launch("pair", "--endpoint", f"127.0.0.1:{port}",
                                 "--transport", args.mode, "--pool", str(args.pool), "--map", f"tcp:{port+1}:{port+2}")
            if await setup.wait() != 0:
                raise RuntimeError("configuration failed")
            processes.append(await launch("run", "ingress.json"))
            await asyncio.sleep(.2)
            processes.append(await launch("run", "exit.json"))
            await ready(port + 1)
            await asyncio.sleep(.5)

            def sample():
                return list(zip(*(resources(p) for p in processes)))

            rss_start, sockets_start = sample()
            peak_idle = list(rss_start)
            pooled=args.mode in ("tcp","tcpmux") or args.pool>1
            ceiling=max(0,(args.pool or (2 if args.lean else 6))-2) if pooled else 0
            extra=1 if args.mode=="tcp" else 0
            allowance=ceiling+extra
            start = time.monotonic()
            cycles = 0
            print(json.dumps(dict(mode=args.mode,pool=args.pool, started=int(time.time()), seconds_requested=args.seconds, clients=args.clients, interval_s=args.interval, lean=args.lean, idle_start_kib=rss_start, sockets_start=sockets_start)),flush=True)
            next_sample = start + 60
            while cycles == 0 or time.monotonic() - start < args.seconds:
                wave = asyncio.gather(*(tcp(port + 1, 65536) for _ in range(args.clients)))
                await asyncio.wait_for(wave, 15)
                cycles += 1
                await asyncio.sleep(min(args.interval, max(.5, args.seconds-(time.monotonic()-start))))
                for attempt in range(20):
                    rss, sockets = sample()
                    if all(n <= ref+allowance for n, ref in zip(sockets, sockets_start)):
                        break
                    await asyncio.sleep(.1)
                else:
                    raise RuntimeError(f"sockets did not drain: {sockets_start} -> {sockets}")
                peak_idle = [max(a, b) for a, b in zip(peak_idle, rss)]
                if time.monotonic() >= next_sample:
                    print(json.dumps(dict(mode=args.mode, cycles=cycles, elapsed=round(time.monotonic()-start,1),connections=cycles*args.clients, idle_kib=rss, sockets=sockets)), flush=True)
                    next_sample += 60
            print(json.dumps(dict(mode=args.mode, lean=args.lean, cycles=cycles,
                                  seconds=round(time.monotonic()-start, 2),
                                  connections=cycles*args.clients, idle_start_kib=rss_start,
                                  max_idle_kib=peak_idle, idle_end_kib=rss,
                                  sockets_start=sockets_start, sockets_end=sockets)), flush=True)
        finally:
            for process in processes:
                await stop(process)
            service.close()
            await service.wait_closed()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("--mode", choices=["h2","quic","wss","tcp","tcpmux"], default="h2")
    parser.add_argument("--seconds", type=float, default=20)
    parser.add_argument("--interval",type=float,default=.5)
    parser.add_argument("--port",type=int)
    parser.add_argument("--clients", type=int, default=32)
    parser.add_argument("--lean", action="store_true")
    parser.add_argument("--pool",type=int,choices=range(9),default=0)
    args = parser.parse_args()
    if args.port is not None and not 1024<=args.port<=65533:
        parser.error("port must be 1024..65533")
    if not math.isfinite(args.interval) or not .1<=args.interval<=300:
        parser.error("interval must be 0.1..300 seconds")
    if not math.isfinite(args.seconds) or args.seconds <= 0 or not 1 <= args.clients <= 256:
        parser.error("seconds must be positive and clients must be 1..256")
    asyncio.run(run(args))
