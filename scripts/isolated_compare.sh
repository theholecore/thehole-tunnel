#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 4 ]]; then
    echo "Usage: $0 PATH_TO_THT PATH_TO_BACKPACK MODE PROFILE" >&2
    exit 2
fi
tht=$(realpath -e -- "$1")
backpack=$(realpath -e -- "$2")
root=$(cd -- "$(dirname -- "$0")/.." && pwd)
case "$3" in
    bp-tcp|bp-tcpmux|bp-quic|bp-wss|tht-tcp|tht-tcpmux|tht-tcpmux-pool|tht-h2|tht-h2-pool|tht-wss|tht-wss-pool|tht-quic) ;;
    *) exit 2 ;;
esac
case "$4" in
    clean|delay|loss|short) ;;
    *) exit 2 ;;
esac
exec bwrap --die-with-parent --unshare-all --uid 0 --gid 0 --cap-add CAP_NET_ADMIN \
    --clearenv --setenv PATH /usr/local/bin:/usr/bin --setenv HOME /root --setenv LANG C.UTF-8 \
    --setenv THT_LAB isolated --ro-bind /usr /usr --tmpfs /usr/local --dir /usr/local/bin \
    --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 --proc /proc \
    --dev /dev --tmpfs /tmp --tmpfs /etc --tmpfs /root --tmpfs /run --tmpfs /var \
    --dir /lab --ro-bind "$root/tests/isolated_compare.py" /lab/compare.py \
    --ro-bind "$backpack" /usr/local/bin/backpack --ro-bind "$tht" /usr/local/bin/tht \
    --chdir /tmp python3 -B /lab/compare.py "$3" "$4"
