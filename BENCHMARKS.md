# TheHole Tunnel 0.5.0 and BackPack 2.2.0

[نمودار و تحلیل فارسی](https://theholecore.github.io/fa/docs/tunnel/benchmarks) · [Interactive comparison](https://theholecore.github.io/docs/tunnel/benchmarks) · [Raw observations and executable hashes](benchmarks/v0.5.0.json)

**Scope** — single-host laboratory measurements. No Iran–abroad transit was measured. These results support a limited pilot. Keep a working fallback for WSS and for services that depend on rapid QUIC recovery.

## Simulated latency and loss

| Transport | Mbit/s | Peak RSS (MiB) | CPU (s/GiB) | Recovery (s) | 64 idle (MiB) | New session (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| TheHole QUIC | 11.54 | 51.11 | 61.44 | 28.38 | 47.63 | 81.31 |
| BackPack QUIC | 9.13 | 87.80 | 188.27 | 0.31 | 83.26 | 81.28 |
| TheHole WSS | 7.47 | 30.21 | 29.44 | 3.64 | 25.51 | 161.46 |
| BackPack WSS | 94.95 | 94.96 | 10.56 | 3.83 | 105.83 | 81.10 |
| TheHole H2 | 6.75 | 27.55 | 25.81 | 3.65 | 24.76 | 161.90 |
| TheHole H2 lean | 6.94 | 25.25 | 13.55 | 3.64 | 25.25 | 161.45 |
| BackPack TCP | 122.83 | 75.36 | 7.47 | 3.63 | 79.48 | 160.71 |
| BackPack TCPMUX | 38.84 | 86.90 | 14.51 | 3.62 | 95.10 | 161.56 |

## Local loopback

| Transport | Mbit/s | Peak RSS (MiB) | CPU (s/GiB) | Recovery (s) | 64 idle (MiB) | New session (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| TheHole QUIC | 1319.33 | 35.10 | 12.61 | 28.13 | 33.45 | 0.69 |
| BackPack QUIC | 1436.70 | 105.74 | 21.49 | 0.11 | 102.11 | 0.69 |
| TheHole WSS | 1972.88 | 27.70 | 9.02 | 3.08 | 24.90 | 0.98 |
| BackPack WSS | 1407.26 | 99.60 | 6.19 | 3.08 | 107.21 | 0.78 |
| TheHole H2 | 2167.91 | 23.09 | 6.53 | 3.08 | 21.99 | 0.73 |
| TheHole H2 lean | 2304.21 | 25.14 | 5.58 | 3.08 | 24.80 | 0.50 |
| BackPack TCP | 1374.98 | 84.32 | 3.63 | 3.08 | 84.49 | 0.66 |
| BackPack TCPMUX | 1264.53 | 76.34 | 7.74 | 3.08 | 79.43 | 0.77 |

## Reading the results

- TheHole used less peak resident memory than BackPack in the paired QUIC and WSS bulk tests. That gap varied. In a separate concurrent repeat, TheHole QUIC peaked at 94.50 MiB and BackPack at 108.85 MiB.
- QUIC payload rates overlapped on the simulated link, with TheHole at 8.33–11.92 Mbit/s and BackPack at 8.34–11.02 Mbit/s. A repeat produced medians of 10.19 and 9.54 Mbit/s. TheHole used less CPU time per GiB in these QUIC trials.
- TheHole led local WSS throughput. Under the impairment profile BackPack led by a wide margin in both passes. Individual BackPack rounds varied from 43.97 to 155.83 Mbit/s in the primary pass. The second pass had medians of 6.85 Mbit/s for TheHole and 63.15 Mbit/s for BackPack.
- Both primary TheHole QUIC trials missed the 25-second recovery deadline after bulk and idle tests. Their raw `ok` fields are false. Completed transfer measurements are retained. The recovery column uses three **separate** restart trials with a 65-second deadline for those two rows. All six retries succeeded in roughly 28 seconds. A full delayed repeat with the longer deadline also recovered in roughly 28 seconds.
- Five minutes with eight persistent TCP streams per mode produced 44,120 verified 8 KiB round trips across the eight modes, with zero observed request failures. This is short-term evidence only.

## Test method

1. Run the official Linux x86_64 executables on an Intel i7-7700HQ, four cores, eight threads, Linux 6.18. Start each pair in a fresh private network namespace. Select the indicated transport explicitly, use default engine settings and enable `--lean` on both ends for the lean row. Use a single reverse TCP mapping, eight clients on the ingress and a loopback echo service at the exit. No controller is involved.
2. For the impaired profile set MTU 1500, turn off TSO, GSO and GRO, and apply Linux netem to the link port in both directions. Set 40 ms per direction, 0.1% packet loss, queue limit 8192 and seed 9231. Leave the local service path unshaped. Actual packet and drop counts vary with protocol and timing. For example, the primary QUIC runs recorded 50 drops for TheHole and 106 for BackPack.
3. Warm up with 8 MiB. Open eight fresh sockets per round. Each sends a 1 MiB window of 64 KiB blocks, then checks every echoed byte before sending again. Take the median of five 128 MiB rounds locally or three 32 MiB rounds under impairment. Count only sent payload once, in decimal Mbit/s. CPU is summed process user and system time per sent GiB averaged over rounds. Peak RSS is the highest sampled sum of both processes during bulk transfer, sampled approximately every 15 ms. It may double-count shared pages. Exclude the driver and echo process from resource counters.
4. Measure the median elapsed time to open a new connection and verify a 96-byte exchange over 12 attempts. Open and validate 64 connections, sample RSS after 500 ms, then verify every connection again. Kill the dialer, pause for 700 ms and relaunch. Measure the delay from relaunch to the first successful new echo. Report the median of three attempts. The pause is excluded. No existing stream continuity is implied.
5. The primary pairs ran sequentially. Background work, including a separate five-minute exchange test and a concurrent repeat, overlapped some runs. In the concurrent repeat all eight modes ran in separate namespaces with a longer 90-second limit per bulk round and 65 seconds for recovery. For the five-minute test, wait 250 ms between batches of eight parallel exchanges and allow up to three seconds for each reply.

The Python driver shares the host with both processes. Default connection pools, flow control, encryption and congestion control differ. H2, TCP and TCPMUX are different transport choices. The benchmark cannot establish maximum line rate, long-term uptime, performance of forwarded UDP or a universal winner.

## BackPack link interoperability

A synthetic v2 reverse TCP setup link was entered through `tht addtunnel`. The official BackPack client created a configuration, connected to the official BackPack server and returned 1 MiB byte for byte. An isolated runner executed the generated unit's start command in place of host systemd. TheHole did not implement the BackPack wire protocol in this test.

Separate v2 direct and reverse migrations created fresh TheHole pairs. Each returned 1 MiB over TCP and 100 UDP datagrams of 1,024 bytes each. See the [migration guide](https://theholecore.github.io/docs/tunnel/backpack) and the [upstream release](https://github.com/AminMGMT/BackPack/releases/tag/v2.2.0).
