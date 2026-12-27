#!/usr/bin/env bash
set -euo pipefail
install_thehole_tunnel() {
    if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
        printf '%s\n' 'TheHole Tunnel requires Linux x86_64.' >&2
        exit 1
    fi
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    curl -q --proto '=https' --proto-redir '=https' -fsSL --retry 2 --connect-timeout 15 --max-time 180 'https://github.com/theholecore/thehole-tunnel/releases/download/v0.5.0/thehole-tunnel-0.5.0-linux-x86_64.tar.gz' -o "$scratch/tht.tgz"
    printf '%s  %s\n' '7daf22120dd6a5767c4b1edff5d520c3a14837c8b814a5ef6b17f87db13838c0' "$scratch/tht.tgz" | sha256sum --quiet -c -
    tar xzf "$scratch/tht.tgz" -C "$scratch"
    if ( : </dev/tty ) 2>/dev/null; then
        bash "$scratch/thehole-tunnel/install.sh" "$@" </dev/tty
    else
        bash "$scratch/thehole-tunnel/install.sh" "$@" </dev/null
    fi
}
install_thehole_tunnel "$@"
