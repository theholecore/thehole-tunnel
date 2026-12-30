import os
import pathlib
import sys
import json
import subprocess

tests = pathlib.Path(__file__).resolve().parent
old, new = [str(pathlib.Path(f).resolve()) for f in sys.argv[1:]]
def version(path):
    return subprocess.check_output([path, "--version"],text=True).split()[-1]
previous,current=version(old),version(new)
if previous==current:
    raise ValueError("use different release versions")
env = dict(os.environ,PYTHONDONTWRITEBYTECODE="1",BENCH_MODES="baseline,h2,quic",TEST_LIMIT="320",MODES="h2,quic,auto")
for index,variant in enumerate([previous,current,"lean","lean",current,previous]):
    program=old if variant==previous else new
    env["TUNNEL_LEAN"]="1" if variant=="lean" else "0"
    for test in ["bench","idle"]:
        result=subprocess.run([sys.executable,str(tests/(test+".py")),program],check=True,text=True,stdout=subprocess.PIPE,timeout=180,env=env)
        rows=[json.loads(line) for line in result.stdout.splitlines()]
        assert len(rows)==3
        for row in rows:
            print(json.dumps(dict(variant=variant,run=index+1,test=test,**row)),flush=True)
