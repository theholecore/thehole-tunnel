#!/usr/bin/env bash
set -euo pipefail
install_thehole_tunnel() {
    if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
        printf '%s\n' 'TheHole Tunnel requires Linux x86_64.' >&2
        exit 1
    fi
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    curl -q --proto '=https' --proto-redir '=https' -fsSL --retry 2 --connect-timeout 15 --max-time 180 'https://github.com/theholecore/thehole-tunnel/releases/download/v0.7.0/thehole-tunnel-0.7.0-linux-x86_64.tar.gz' -o "$scratch/tht.tgz"
    printf '%s  %s\n' 'e5086da9d76a55b00734bab905a394ed234b5d8f9ca45ca460961aecce875754' "$scratch/tht.tgz" | sha256sum --quiet -c -
    tar xzf "$scratch/tht.tgz" -C "$scratch"
    if ( : </dev/tty ) 2>/dev/null; then
        bash "$scratch/thehole-tunnel/install.sh" "$@" </dev/tty
    else
        bash "$scratch/thehole-tunnel/install.sh" "$@" </dev/null
    fi
}
install_thehole_tunnel "$@"
