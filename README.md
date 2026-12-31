<p align="center">
  <a href="https://github.com/theholecore/thehole-tunnel">
    <img src=".github/assets/banner.png" alt="thehole tunnel — Encrypted Tunnels for Linux" width="100%">
  </a>
</p>

<h1 align="center">thehole tunnel</h1>

<p align="center">
  <strong>Mutually-authenticated TCP/UDP tunnels for Linux — TCP, TCPMUX, H2, QUIC &amp; WSS — with <a href="https://github.com/theholecore/gozar">Gozar</a> integration</strong>
</p>

<p align="center">
  <a href="https://github.com/theholecore/thehole-tunnel/releases/latest">
    <img src="https://img.shields.io/github/v/release/theholecore/thehole-tunnel?style=flat-square&color=007BB5&label=release" alt="Latest Release">
  </a>
  <a href="https://github.com/theholecore/thehole-tunnel/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/theholecore/thehole-tunnel/ci.yml?event=pull_request&style=flat-square&label=CI" alt="CI">
  </a>
  <a href="https://theholecore.github.io">
    <img src="https://img.shields.io/badge/docs-theholecore.github.io-007BB5?style=flat-square" alt="Official Documentation">
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/theholecore/thehole-tunnel?style=flat-square&color=6E6E6E" alt="AGPL-3.0 License">
  </a>
  <a href="https://www.rust-lang.org">
    <img src="https://img.shields.io/badge/rust-edition%202024-F08700?style=flat-square&logo=rust&logoColor=white" alt="Rust Edition 2024">
  </a>
  <a href="#quick-start">
    <img src="https://img.shields.io/badge/platforms-Linux%20x86__64-6E6E6E?style=flat-square" alt="Platforms: Linux x86_64">
  </a>
  <a href="https://github.com/theholecore/gozar">
    <img src="https://img.shields.io/badge/panel-Gozar-007BB5?style=flat-square" alt="Paired Panel">
  </a>
  <a href="https://github.com/theholecore/thehole-tunnel">
    <img src="https://img.shields.io/github/stars/theholecore/thehole-tunnel?style=flat-square&color=6E6E6E" alt="GitHub Stars">
  </a>
</p>

<p align="center">
  <strong>English</strong> · <a href="README-fa.md">فارسی</a> · <a href="https://theholecore.github.io">Website &amp; Docs</a> · <a href="https://github.com/theholecore/thehole-tunnel/releases">Releases</a> · <a href="BENCHMARKS.md">Field results</a>
</p>

---

## Table of Contents

- [Overview](#overview)
- [Features](#features)
- [Quick Start](#quick-start)
- [Gozar Integration](#gozar-integration)
- [Transport Selection](#transport-selection)
- [Upgrades](#upgrades)
- [BackPack Migration](#backpack-migration)
- [Compatibility and Measurements](#compatibility-and-measurements)
- [Health Checks](#health-checks)
- [Build from Source](#build-from-source)
- [Reporting Problems](#reporting-problems)
- [License](#license)

---

## Overview

**thehole tunnel** (`tht`) is a memory-safe, single-binary Rust tunnel engine for Linux x86_64. It connects two hosts with mutually-authenticated TLS 1.3 and forwards TCP and UDP services over `tcp`, `tcpmux`, `h2`, `wss`, `quic`, or `auto`.

It can run standalone with private configuration files and one-time pairing links, or be managed from [Gozar](https://github.com/theholecore/gozar). In managed mode each node connects with its own key and the existing least-privilege allow-list model. The panel is not in the data path, and a compatible Gozar server with CLI enrollment is required for panel management.

---

## Features

- **Mutually-authenticated transport** — TLS 1.3 with a per-node identity; private keys stay on their node.
- **Multiple transports** — `tcp`, `tcpmux`, `h2`, `wss`, `quic`, and `auto`.
- **Flexible forwarding** — direct or reverse roles, up to 32 TCP/UDP mappings, backup ports, round-robin load balancing, link groups with priority, and connection pools.
- **Standalone or managed** — Persian terminal menu, one-time `thehole://` pairing links, systemd units, and Gozar agent synchronization.
- **BackPack compatibility** — import/migrate BackPack port mappings without carrying over private keys or interface-specific transports.
- **Operational tooling** — `tht doctor` diagnostics, offline installer, release checksums, and Prometheus-facing status in Gozar.

---

## Quick Start

Run the installer on both Linux x86_64 hosts:

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash
```

For offline installation, download the single-file [installer](https://github.com/theholecore/thehole-tunnel/releases/latest/download/tht-install.sh) and run it with `sudo bash tht-install.sh`. Release files and `SHA256SUMS` are on the [releases page](https://github.com/theholecore/thehole-tunnel/releases).

1. **Optional Gozar management:** before creating tunnels, run `sudo tht panel` on both hosts and provide the HTTPS panel URL and the node's own key. Gozar must support CLI tunnel enrollment. Skip this step for standalone operation.
2. **On the first host:** run `sudo tht create`. In reverse mode, enter the ingress IP and ports. For example, mapping `8080:9000` connects ingress port `8080` to port `9000` on the destination. The ingress listens on `127.0.0.1` by default.
3. **On the second host:** keep the first terminal open and run `sudo tht addtunnel`. Paste the private `thehole://` link and confirm the ports after reviewing them. The link is intended for one-time setup and is valid for 10 minutes by default.
4. **Check status:** run `sudo tht status`. Managed tunnels appear in Gozar after both nodes confirm. For legacy standalone profiles, run `sudo tht adopt NAME` on both sides; adopting stops the standalone process.

The default link port is `7443`. TCP is required for setup. Keep the TCP port open for TCP, TCPMUX, H2, and WSS. `auto` and QUIC also require UDP access. Allow only the peer access that is needed.

See the [Gozar guide](https://theholecore.github.io/docs/tunnel/gozar), [BackPack migration guide](https://theholecore.github.io/docs/tunnel/backpack), and [quick start](https://theholecore.github.io/docs/tunnel/quick-start).

---

## Gozar Integration

- Run `sudo tht panel` before creating tunnels on either host. Each side receives its own node key through a hidden prompt.
- Use the same HTTPS panel URL on both nodes; one controller is required per node.
- Tunnels created with `create` and `addtunnel` register automatically after both nodes connect.
- Use `sudo tht adopt NAME` on both sides to migrate an existing standalone profile to Gozar.
- Managed agents keep their local allow-list rules. If the controller is unreachable for more than 60 seconds, managed tunnels stop.

The Gozar panel is the control plane; tunnel traffic goes directly between the two nodes.

---

## Transport Selection

| Method | Use | `--pool` |
|---|---|---|
| `tcp` | One TLS connection per TCP stream; spare connections reduce stream startup latency. | 1–8, or 0 for automatic |
| `tcpmux` | Multiple TCP streams over shared TLS connections with HTTP/2 framing and a dedicated ALPN. | 1–8, or 0 for automatic |
| `h2` / `wss` | Single connection for TCP and UDP, or multiple connections for TCP ports. | 0 or 1 for single mode; 2–8 for parallel mode |
| `auto` / `quic` | TCP and UDP mappings. | 0 only |

For TCP and TCPMUX the default cap is 6; with `--lean` it becomes 2. The agent starts with at most two spare connections, adds capacity with load, and reduces it after idle periods. In TCP mode the number of active connections can exceed `--pool`. Use `--limit` to control concurrent streams. Start with a pool of 2 on small nodes and 4 on busy paths, then decide from observed rate and RSS.

---

## Upgrades

Before upgrading from 0.5, back up both nodes. Run the normal installer on both hosts during a maintenance window, restart the affected services, and verify `tht --version` on each node. Staging with `--stage` requires an existing 0.6 controller running systemd. Test automatic selection only on an idle, dedicated pair because it can interrupt traffic. Optional Gozar features require a compatible panel, distributed separately.

---

## BackPack Migration

To keep BackPack serving, the second host needs the BackPack engine. If it is not installed, the command below downloads BackPack 2.2.0 from its official release and verifies the package SHA-256:

```bash
curl -fsSL https://raw.githubusercontent.com/theholecore/thehole-tunnel/main/install.sh | sudo bash -s -- --with-backpack addtunnel
```

Only accept a `backpack://` link from a trusted server. After validation, TheHole hands the link to `backpack addtunnel`. In this mode the service is managed by BackPack and the temporary link appears in the process arguments.

To migrate ports to TheHole, run `sudo tht addtunnel --migrate` on the listener and enter the old link. Occupied ports must be free first. Use `--endpoint IP:PORT` to choose a new address and port. On the other side, enter the **new** link with `sudo tht addtunnel`. This migration covers convertible TCP and UDP ports; BackPack network-interface settings, keys, and proprietary transports are not transferred.

Use `sudo tht addtunnel --inspect` to preview a setup link without applying it.

---

## Compatibility and Measurements

For local TCP and UDP mappings (up to 32 entries), test first on a free port. Every protocol is counted separately. In the local BackPack v2 link test, the official BackPack engine ran on both sides. Direct and reverse migration were also verified with a fresh TheHole pair for TCP and UDP.

In the [Iran–Türkiye measurements](BENCHMARKS.md), TCPMUX with a pool cap of two had a median of **183.30 Mbit/s** across three rounds. The range of 96.09–225.93 Mbit/s shows sensitivity to path conditions. QUIC produced no verified response on that route. Before a full replacement, measure behavior at peak hours and recovery after interruptions, and keep a rollback path. Raw data is in [`benchmarks/v0.7.0.json`](benchmarks/v0.7.0.json).

---

## Health Checks

`tht doctor` validates the configuration and identity when given `--file`, probes the plan's endpoints over TCP, and measures TCP reachability and quality for `--target`. Both inputs may be combined. The command is local and read-only: it changes no existing files or services, does not change the active tunnel, and never prints private keys. At least one of `--file` or `--target` is required.

```bash
tht doctor --file ingress.json
tht doctor --target 203.0.113.10:7443 --attempts 15 --json
```

Output is text by default; `--json` prints a stable report with `version`, `tunnel_id`, `checks`, and `path`. The exit code is `0` when no check has `fail` status and `1` otherwise. `--attempts` defaults to 15 and accepts 1–60; `--timeout-ms` controls each TCP connect timeout (default 1000 ms, range 1–60000). These measurements describe TCP reachability and RTT/jitter only; they are not a substitute for testing the service behind the tunnel.

---

## Build from Source

The repository includes the Rust source. Rust 1.90 or newer is required:

```bash
cargo build --release --locked
sudo bash install-kit.sh --no-menu
```

`install.sh` installs the latest published release; `install-kit.sh` installs the binary built in this checkout. To produce the release archive, source archive, installer, and checksums locally:

```bash
python3 scripts/package.py target/release/thehole-tunnel dist
```

The [release workflow](.github/workflows/release.yml) uses the same packaging step when a draft release is dispatched.

---

## Reporting Problems

Include versions, direction, transport, and a redacted error in a [new issue](https://github.com/theholecore/thehole-tunnel/issues/new/choose). Keep setup links, node keys, tokens, IP addresses, and configuration files private.

This repository contains the source, installer, and Linux release binaries. The panel and private node configurations are separate.

---

## License

Licensed under the [GNU Affero General Public License v3.0](LICENSE).
