#!/usr/bin/env bash
set -euo pipefail
umask 022
base=$(cd -- "$(dirname -- "$0")" && pwd)
if [[ -f "$base/SHA256SUMS" ]]; then
    (cd "$base"; sha256sum --strict --quiet -c SHA256SUMS)
fi
bin="$base/bin/thehole-tunnel"
if [[ ! -x "$bin" ]]; then
    bin="$base/target/release/thehole-tunnel"
fi
if [[ ! -x "$bin" ]]; then
    printf '%s\n' 'باینری یافت نشد. در سورس ابتدا cargo build --release --locked را اجرا کنید.' >&2
    exit 1
fi
with_backpack=0
if [[ ${1:-} == --with-backpack ]]; then
    with_backpack=1
    shift
fi
manage=0
stage_only=0
if [[ ${1:-} == --managed-updates || ${1:-} == --stage ]]; then
    manage=1
    if [[ $1 == --stage ]]; then stage_only=1; fi
    shift
fi
portable=0
mode=system
if [[ ${1:-} == --portable ]]; then
    [[ -n ${2:-} ]] || { echo 'Usage: --portable DIRECTORY' >&2; exit 1; }
    prefix=$(realpath -m -- "$2")
    portable=1
    shift 2
elif [[ $EUID -eq 0 ]]; then
    prefix=/usr/local
    units=/etc/systemd/system
    template="$base/deploy/thehole-quick@.service"
    ctl=(systemctl)
else
    prefix="$HOME/.local"
    mode=user
    units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
    template="$base/deploy/user/thehole-quick@.service"
    ctl=(systemctl --user)
fi
bin_dir="$prefix/bin"
store="$prefix/lib/thehole-tunnel"
mkdir -p "$bin_dir" "$store"
if (( manage && !portable )); then
    [[ "$mode" == system && -d /run/systemd/system ]] || { echo "Managed releases require systemd and root." >&2; exit 1; }
fi
if (( stage_only )); then
    [[ -x "$store/tht" ]] || { echo "Install the agent before staging a new version." >&2; exit 1; }
fi
exec 8>"$store/.switch.lock"
flock -n 8 || { echo "Version change in progress." >&2; exit 1; }
target=../lib/thehole-tunnel/tht
if [[ -e "$bin_dir/tht" || -L "$bin_dir/tht" ]]; then
    if [[ $(readlink -- "$bin_dir/tht" || true) != "$target" ]]; then
        printf 'Existing file left unchanged: %s/tht\n' "$bin_dir" >&2
        exit 1
    fi
fi
stage=$(mktemp -d "$store/.stage.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
if (( with_backpack )); then
    if [[ -e "$bin_dir/backpack" || -L "$bin_dir/backpack" ]]; then
        printf 'Existing BackPack preserved at %s/backpack\n' "$bin_dir"
    elif command -v backpack > /dev/null; then
        printf 'Using installed BackPack at %s\n' "$(command -v backpack)"
    else
        [[ $(uname -m) == x86_64 ]] || { echo "BackPack requires Linux x86_64 for this installer." >&2; exit 1; }
        curl -q --proto '=https' --proto-redir '=https' -fsSL --retry 2 --connect-timeout 15 --max-time 180 https://github.com/AminMGMT/BackPack/releases/download/v2.2.0/backpack_linux_amd64.tar.gz -o "$stage/backpack.tgz"
        printf '%s  %s\n' 'c47da5c9523e1b4bfb7ffeb36237e720e502a9ca28e1462f85fb65ceac8b4dd8' "$stage/backpack.tgz" | sha256sum --quiet -c -
        tar -xOzf "$stage/backpack.tgz" backpack > "$stage/backpack"
        chmod 0755 "$stage/backpack"
        ln -- "$stage/backpack" "$bin_dir/backpack"
        rm -f -- "$stage/backpack" "$stage/backpack.tgz"
        printf 'BackPack v2.2.0 ✓\n'
    fi
    export PATH="$bin_dir:$PATH"
fi
install -m 0755 "$bin" "$stage/tht"
"$stage/tht" --version
if [[ -f "$store/tht" && ! -L "$store/tht" ]] && ! cmp -s "$stage/tht" "$store/tht"; then
    if [[ $("$store/tht" --version) == "thehole-tunnel 0.6.0" ]]; then
        if [[ ! "$store/tht" -ef "$store/tht.previous" ]]; then
            ln -- "$store/tht" "$stage/previous"
            mv -Tf -- "$stage/previous" "$store/tht.previous"
        fi
    elif (( stage_only )); then
        printf '%s\n' "No supported previous slot." >&2
        exit 1
    fi
fi
ln -- "$stage/tht" "$stage/release"
mv -Tf -- "$stage/release" "$store/tht.release"
if (( stage_only )); then rm -- "$stage/tht"; else mv -Tf -- "$stage/tht" "$store/tht"; fi
if [[ ! -L "$bin_dir/tht" ]]; then ln -s -- "$target" "$bin_dir/tht"; fi
if [[ ! -e "$bin_dir/thehole-tunnel" && ! -L "$bin_dir/thehole-tunnel" ]]; then
    ln -s tht "$bin_dir/thehole-tunnel"
fi
rmdir -- "$stage"
trap - EXIT
if (( ! portable )) && command -v systemctl >/dev/null && [[ -d /run/systemd/system ]]; then
    mkdir -p -- "$units"
    install -m 0644 "$template" "$units/thehole-quick@.service"
    install -m 0644 "$(dirname -- "$template")/thehole-controller.service" "$units/thehole-controller.service"
    if (( manage )); then
        install -m 0644 "$base/deploy/thehole-release.service" "$base/deploy/thehole-release.timer" "$units"
    fi
    if "${ctl[@]}" daemon-reload; then
        if (( manage )); then "${ctl[@]}" enable --now thehole-release.timer; fi
        printf 'systemd (%s) ✓\n' "$mode"
    else
        printf '%s\n' 'systemd در دسترس نیست. از حالت --foreground استفاده کنید.' >&2
    fi
fi
printf '✓  %s/tht\n' "$bin_dir"
exec 8>&-
if (( stage_only )); then exit 0; fi
if [[ ${1:-} == --no-menu ]]; then exit 0; fi
if (( $# > 0 )) || [[ -t 0 ]]; then exec "$bin_dir/tht" "$@"; fi
