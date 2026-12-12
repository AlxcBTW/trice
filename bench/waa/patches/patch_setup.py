#!/usr/bin/env python3
"""Repairs WAA's VM setup folder (vm/setup, served to the VM as \\host.lan\\Data) where its
downloads no longer work. Idempotent. usage: patch_setup.py <setup folder>

1. LibreOffice 24.8.2: the pinned mirrors answer 404; the same build is in The Document
   Foundation's archive, which becomes the first mirror.
2. Caddy: the build API WAA downloads from can hang for half an hour; the official GitHub
   release (checksum verified) is copied from the share instead.
3. pywin32 cannot import win32ui without the MFC runtime, which kills WAA's in-VM server;
   Microsoft's VC++ redistributable is installed before the server's packages.
4. WAA's server and proxy console windows run hidden, so nothing that works on the desktop
   (an agent) can type into or close them.
Found by others running WAA in 2026 (YordiLorenzo/oriel bench/waa) and checked here against
the VM's own logs.
"""
import hashlib, io, json, pathlib, sys, urllib.request, zipfile

CADDY = "https://github.com/caddyserver/caddy/releases/download/v2.11.7/caddy_2.11.7_windows_amd64.zip"
SUMS = "https://github.com/caddyserver/caddy/releases/download/v2.11.7/caddy_2.11.7_checksums.txt"
LO = "https://downloadarchive.documentfoundation.org/libreoffice/old/24.8.2.1/win/x86_64/LibreOffice_24.8.2.1_Win_x86-64.msi"
MARK = "# trice-waa patch"

root = pathlib.Path(sys.argv[1])
cfg_path = root / "tools_config.json"
cfg = json.loads(cfg_path.read_text(encoding="utf-8"))
if cfg["LibreOffice"]["mirrors"][0] != LO:
    cfg["LibreOffice"]["mirrors"].insert(0, LO)
    cfg_path.write_text(json.dumps(cfg, indent=4), encoding="utf-8")

exe = root / "caddy" / "caddy.exe"
if not exe.exists():
    blob = urllib.request.urlopen(CADDY, timeout=120).read()
    sums = urllib.request.urlopen(SUMS, timeout=60).read().decode()
    want = next(l.split()[0] for l in sums.splitlines() if l.endswith("windows_amd64.zip"))
    got = (hashlib.sha512 if len(want) == 128 else hashlib.sha256)(blob).hexdigest()
    if got != want:
        sys.exit("caddy checksum mismatch")
    exe.parent.mkdir(exist_ok=True)
    exe.write_bytes(zipfile.ZipFile(io.BytesIO(blob)).read("caddy.exe"))

setup = root / "setup.ps1"
s = setup.read_text(encoding="utf-8")
if MARK not in s:
    a = "# Check if Caddy is already installed by checking the Caddy executable path"
    b = "# - Windows Arena Server Setup"
    assert s.count(a) == 1 and s.count(b) == 1, "setup.ps1 anchors not found"
    s = s.replace(a, f"""{MARK}: Caddy from the share
if (-not (Test-Path $caddyProxyExecutablePath)) {{
    Copy-Item "$scriptFolder\\caddy\\caddy.exe" $caddyProxyExecutablePath
    Add-Content -Path $PROFILE -Value "Set-Alias -Name $caddyProxyAlias -Value `"$caddyProxyExecutablePath`""
}}
{a}""")
    s = s.replace(b, f"""{MARK}: the MFC runtime pywin32's win32ui needs
$vcRedist = "$env:TEMP\\vc_redist.x64.exe"
Invoke-WebRequest -UseBasicParsing https://aka.ms/vs/17/release/vc_redist.x64.exe -OutFile $vcRedist
Start-Process $vcRedist -ArgumentList '/install', '/quiet', '/norestart' -Wait

{b}""")
    setup.write_text(s, encoding="utf-8")

logon = root / "on-logon.ps1"
l = logon.read_text(encoding="utf-8")
if MARK not in l:
    oc = 'Start-Process -NoNewWindow -FilePath "powershell" -ArgumentList "-Command", "caddy reverse-proxy --from :9222 --to :1337"'
    osrv = "python $pythonScriptFile --port $pythonServerPort"
    assert l.count(oc) == 1 and l.count(osrv) == 1, "on-logon.ps1 anchors not found"
    l = l.replace(oc, f'{MARK}: hidden windows\nStart-Process -WindowStyle Hidden -FilePath "powershell" -ArgumentList "-Command", "caddy reverse-proxy --from :9222 --to :1337"')
    # (Get-Command python) follows the profile alias to the Python setup installed
    l = l.replace(osrv, 'Start-Process -WindowStyle Hidden -FilePath (Get-Command python).Definition -ArgumentList $pythonScriptFile, "--port", $pythonServerPort')
    logon.write_text(l, encoding="utf-8")
print("patched")
