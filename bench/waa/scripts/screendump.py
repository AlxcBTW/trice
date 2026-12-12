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
import zlib, struct
data = open(ppm, "rb").read()
# P6 <w> <h> <max>\n then RGB bytes; no external libraries needed
parts, pos = [], 0
while len(parts) < 4:
    while data[pos:pos+1].isspace(): pos += 1
    e = pos
    while not data[e:e+1].isspace(): e += 1
    parts.append(data[pos:e]); pos = e
pos += 1
w, h = int(parts[1]), int(parts[2])
raw = b"".join(b"\x00" + data[pos + y*w*3: pos + (y+1)*w*3] for y in range(h))
def chunk(t, d):
    c = struct.pack(">I", len(d)) + t + d
    return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
open(out, "wb").write(png)
os.remove(ppm)
