"""Test the offline kit in isolated prefixes with a real pseudo-terminal."""
from pathlib import Path
import os
import pty
import select
import subprocess
import sys
import tempfile
import termios
import time


def interact(command, steps):
    master, slave = pty.openpty()
    state = termios.tcgetattr(slave)
    output = b""
    try:
        process = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave)
        try:
            for marker, data in steps:
                deadline = time.monotonic() + 10
                while marker.encode() not in output:
                    wait = deadline - time.monotonic()
                    assert wait > 0 and select.select([master], [], [], wait)[0], marker
                    output += os.read(master, 8192)
                if data.startswith(b"thehole://"):
                    assert not termios.tcgetattr(slave)[3] & termios.ECHO
                os.write(master, data)
            code = process.wait(5)
            while select.select([master], [], [], 0)[0]:
                output += os.read(master, 8192)
            assert termios.tcgetattr(slave) == state
            return code, output
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    finally:
        os.close(slave)
        os.close(master)


def main(root, kit):
    prefix = root / "test prefix"
    command = ["bash", kit, "--portable", prefix]
    code, output = interact(command, [("انتخاب", b"0\n")])
    assert code == 0 and b"TheHole Tunnel" in output
    tht = prefix / "bin/tht"
    assert tht.samefile(prefix / "bin/thehole-tunnel")
    print("PASS offline interactive install and menu")
    subprocess.run(command + ["--no-menu"], check=True, stdout=subprocess.DEVNULL)
    print("PASS reinstall in the same prefix")
    piped = ["bash", "-s", "--", "--portable", prefix, "--no-menu"]
    subprocess.run(piped, input=kit.read_bytes(), check=True, stdout=subprocess.DEVNULL)
    assert subprocess.check_output([tht, "--version"], text=True).strip() == "thehole-tunnel 0.7.0"
    print("PASS installer works from a shell pipeline")
    secret = b"thehole://private-test-token"
    for end in (b"\n", b"\x03", b"\x04", b"x" * 800 + b"\n"):
        code, output = interact([tht, "addtunnel"], [("(مخفی)", secret + end)])
        assert code != 0 and secret not in output
    code, output = interact([tht], [("انتخاب", b"2\n"), ("(مخفی)", secret + b"\x03")])
    assert code != 0 and secret not in output
    print("PASS hidden paste, cancellation and terminal restoration")
    broken = root / "bad.sh"
    script = kit.read_bytes()
    marker = b"__THT_PAYLOAD__'\n"
    pos = script.index(marker) + len(marker) + 99
    broken.write_bytes(script[:pos] + (b"A" if script[pos] != 65 else b"B") + script[pos + 1:])
    result = subprocess.run(["bash", broken, "--portable", root / "bad", "--no-menu"], capture_output=True)
    assert result.returncode != 0 and not (root / "bad").exists()
    print("PASS damaged embedded archive rejected before installing")
    tht.unlink()
    tht.write_text("unrelated")
    assert subprocess.run(command + ["--no-menu"], capture_output=True).returncode != 0
    assert tht.read_text() == "unrelated"
    print("PASS unrelated tht executable preserved")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        main(Path(directory), Path(sys.argv[1]).resolve())
