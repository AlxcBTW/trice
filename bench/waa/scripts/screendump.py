#!/usr/bin/env python3
"""Takes a screenshot of the VM through QEMU's QMP socket (port 7200 in the
container) and writes it as PNG. Runs inside the container: screendump.py out.png"""
import json, socket, sys, time, os
out = sys.argv[1]
ppm = "/tmp/shot.ppm"
s = socket.create_connection(("127.0.0.1", 7200), timeout=10)
f = s.makefile("rw")
f.readline()
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r:
            return r
cmd("qmp_capabilities")
r = cmd("screendump", filename=ppm)
if "error" in r:
    sys.exit(str(r))
time.sleep(1)
from PIL import Image
Image.open(ppm).save(out)
os.remove(ppm)
