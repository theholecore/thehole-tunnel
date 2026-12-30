"""Build the offline Linux x86_64 installer and project archives from a release binary."""
import argparse
import base64
import hashlib
import io
import gzip
import json
from pathlib import Path
import subprocess
import tarfile
import tomllib
import zipfile


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_installer(path, archive):
    header = r"""#!/usr/bin/env bash
set -euo pipefail
if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
    echo 'این بسته مخصوص Linux x86_64 است.' >&2
    exit 1
fi
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
base64 -d > "$scratch/kit.tgz" <<'__THT_PAYLOAD__'
"""
    trailer = r"""__THT_PAYLOAD__
printf '%s  %s\n' '@SHA256@' "$scratch/kit.tgz" | sha256sum --quiet -c -
tar xzf "$scratch/kit.tgz" -C "$scratch"
if [[ ! -t 0 ]] && ( : </dev/tty ) 2>/dev/null; then
    bash "$scratch/thehole-tunnel/install.sh" "$@" </dev/tty
else
    bash "$scratch/thehole-tunnel/install.sh" "$@"
fi
"""
    with path.open("wb") as file:
        file.write(header.encode())
        file.write(base64.encodebytes(archive.read_bytes()))
        file.write(trailer.replace("@SHA256@", digest(archive)).encode())
    path.chmod(0o755)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    base = args.output.resolve()
    base.mkdir(parents=True, exist_ok=True)
    root = Path(__file__).resolve().parents[1]
    version = tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"]
    binary = args.binary.resolve()
    with binary.open("rb") as elf:
        header = elf.read(20)
    if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\x3e\x00":
        raise SystemExit("Expected Linux x86_64 ELF")
    if subprocess.check_output([binary, "--version"], text=True).strip() != f"thehole-tunnel {version}":
        raise SystemExit("Version mismatch")
    patterns = [
        ".gitignore", "Cargo.toml", "Cargo.lock", "install.sh", "install-kit.sh", "*.md", "*.jsonl",
        "src/**/*.rs", "deploy/**/*.service", "deploy/*.timer", "deploy/*.example", "deploy/*.yml",
        "integration/*.patch", "tests/*.py", "tests/*.rs", "scripts/*.py", "scripts/*.sh",
    ]
    files = {f.relative_to(root).as_posix(): f for pattern in patterns for f in sorted(root.glob(pattern))}
    if any(f.is_symlink() or not f.is_file() for f in files.values()):
        raise SystemExit("Only regular files can be packaged")
    kit = root / "install-kit.sh"
    if not kit.is_file():
        kit = root / "install.sh"
    source = base / "thehole-tunnel-source.zip"
    archive = base / f"thehole-tunnel-{version}-linux-x86_64.tar.gz"
    installer = base / "tht-install.sh"
    with zipfile.ZipFile(source, "w", zipfile.ZIP_DEFLATED) as z:
        for name, file in files.items():
            z.write(file, "thehole-tunnel/" + name)
    runtime = ["install.sh", "deploy/thehole-release.timer", "deploy/thehole-release.service", "deploy/thehole-quick@.service", "deploy/user/thehole-quick@.service",
               "deploy/thehole-controller.service", "deploy/user/thehole-controller.service"]
    payload = {name:files[name].read_bytes() for name in runtime if name != "install.sh"}
    payload["install.sh"] = kit.read_bytes()
    payload["bin/thehole-tunnel"] = binary.read_bytes()
    metadata=json.loads(subprocess.check_output(["cargo","metadata","--format-version","1","--locked","--offline",
                                                  "--filter-platform","x86_64-unknown-linux-gnu"],cwd=root))
    licenses={}
    for pkg in sorted(metadata["packages"],key=lambda p:p["id"]):
        if not pkg["source"]:
            continue
        path = Path(pkg["manifest_path"]).parent
        for pattern in ["LICENSE*","COPYING*","NOTICE*","license-mit","license-apache"]:
            for f in sorted(path.glob(pattern)):
                if f.is_file() and f.suffix not in (".pdf",".zip"):
                    value=f.read_text(errors="replace").strip()
                    name=pkg["name"]+" "+pkg["version"]
                    if name not in licenses.setdefault(value,[]):
                        licenses[value].append(name)
    payload["THIRD-PARTY-NOTICES.txt"] = ("\n\n".join(", ".join(names)+"\n\n"+v for v,names in licenses.items())+"\n").encode()
    payload["SHA256SUMS"] = "".join(f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name,data in payload.items()).encode()
    with archive.open("wb") as file, gzip.GzipFile(filename="",fileobj=file,mode="wb",mtime=0) as gz, tarfile.open(fileobj=gz,mode="w") as t:
        for name,data in payload.items():
            info=tarfile.TarInfo("thehole-tunnel/"+name)
            info.mode = 0o755 if name in ("bin/thehole-tunnel", "install.sh") else 0o644
            info.size=len(data)
            t.addfile(info,io.BytesIO(data))
    bootstrap = base / "install.sh"
    bootstrap.write_text((root/"scripts/bootstrap.sh").read_text().replace("@VERSION@",version).replace("@SHA256@",digest(archive)))
    bootstrap.chmod(0o755)
    write_installer(installer, archive)
    sums = "".join(f"{digest(x)}  {x.name}\n" for x in (archive, source, installer, bootstrap))
    (base / "SHA256SUMS").write_text(sums)
    print(sums, end="")


if __name__ == "__main__":
    main()
