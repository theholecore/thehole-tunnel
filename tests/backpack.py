"""Offline interop with synthetic v1 and v2 links. No third-party system service is installed."""
import base64
import gzip
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

binary = str(Path(sys.argv[1]).resolve())


def old_link(payload):
    return b"backpack://1." + base64.urlsafe_b64encode(gzip.compress(payload)).rstrip(b"=")


def test(root, link, direct, endpoint):
    inspect=sp.run([binary,"addtunnel","--inspect"],input=link, capture_output=True, timeout=5)
    assert inspect.returncode==0 and b"25511=25512" in inspect.stderr
    assert b"Z00y" not in inspect.stderr + inspect.stdout and link not in inspect.stderr
    first=root/"first"
    second=root/"second"
    host=sp.Popen([binary,"addtunnel","--migrate","--endpoint",endpoint,"--dir",first,"--save-only","--yes"],
                  stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE)
    try:
        host.stdin.write(link+b"\n")
        host.stdin.flush()
        invite=host.stdout.readline()
        assert invite.startswith(b"thehole://v1/")
        peer=sp.run([binary,"addtunnel","--dir",second,"--save-only","--yes"],input=invite,capture_output=True,timeout=10)
        assert not peer.returncode and host.wait(10)==0
        for path in [first,second]:
            file=next(path.glob("*.json"))
            data=file.read_bytes()
            p=json.loads(data)["plan"]
            assert p["reverse"]== (not direct)
            assert [(m["listen"],m["target"],m["udp"]) for m in p["maps"]]==[(25511,25512,False),(25511,25512,True),(25513,25513,False),(25513,25513,True)]
            assert link not in data and b"Z00y" not in data
        print("PASS",link[:12].decode(),"direct" if direct else "reverse","TCP+UDP migration and fresh peer")
    finally:
        if host.poll() is None:
            host.terminate()
            host.wait()
    shim=root/"backpack"
    shim.write_text('#!/bin/sh\n[ "$1" = addtunnel ] && [ "$2" = --name ] && [ "$3" = qa ] && [ "$4" = "$EXPECTED" ] && [ "$#" = 4 ] && touch invoked\n')
    shim.chmod(0o700)
    env=dict(os.environ,PATH=str(root)+":"+os.environ["PATH"],EXPECTED=link.decode())
    result=sp.run([binary,"addtunnel","--name","qa","--yes"],input=link+b"\n",env=env,cwd=root,capture_output=True)
    assert result.returncode==0 and (root/"invoked").exists()
    assert link not in result.stderr+result.stdout
    print("PASS exact link handoff and name to CLI test double")


if __name__=="__main__":
    old=old_link(json.dumps(dict(k="reverse",f="iran",tr="tcp",p="25510",h="127.0.0.1",
                                t="Z00y"*16,po="25511=25512, 25513",u=True)).encode())
    v2=Path(sys.argv[2]).read_bytes().splitlines() if len(sys.argv)>2 else [
        b"backpack://2.AAEAAQECAgQLALpxlvkdrh15AwRAHBCpvu_5FMHGRl-ypTpPL5-0jwHFKTr1sDcxvqZtmymJWIwzmqCyhLtSSVUcOcdoBAEEBwOmxwEIAn8AAAEKABIyNTUxMT0yNTUxMiwgMjU1MTMLDIwVHgECfwAAAdEGEw",b"backpack://2.AAEBAQECAgQLALpxlvkdrh15AwRAHBCpvu_5FMHGRl-ypTpPL5-0jwHFKTr1sDcxvqZtmymJWIwzmqCyhLtSSVUcOcdoBAEEBwOmxwEIAn8AAAEKABIyNTUxMT0yNTUxMiwgMjU1MTMLDIwVHgECfwAAAYbTHg"
    ]
    for i,link in enumerate([old,*v2]):
        with tempfile.TemporaryDirectory() as folder:
            test(Path(folder),link,i==2,"127.0.0.1:"+str(26540+i))
    bad=v2[0][:-4]+b"AAAA"
    for broken in [bad,b"backpack://t.aaaa",b"backpack://2.Zg",b"backpack://3.YWJj",old_link(b"x"*70000),old[:-8]]:
        result=sp.run([binary,"addtunnel","--inspect"],input=broken,capture_output=True)
        assert result.returncode and broken not in result.stderr+result.stdout
    print("PASS bad checksum, connection tests, future versions, truncated or oversized payloads rejected")
