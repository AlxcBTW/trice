# Installs Trice for this user on Windows, then sets it up:
#
#   irm https://raw.githubusercontent.com/AlxcBTW/trice/main/install.ps1 | iex
#
# It downloads the latest release into %LOCALAPPDATA%\Programs\Trice,
# checks its SHA-256, adds the folder to this user's PATH and starts
# `trice onboard`. No administrator rights are needed.
#
# For testing: TRICE_RELEASE points at another folder or address with the
# release files, and TRICE_NO_ONBOARD=1 skips onboarding.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$asset = 'trice-windows-x64.zip'
$release = $env:TRICE_RELEASE
if (-not $release) { $release = 'https://github.com/AlxcBTW/trice/releases/latest/download' }
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Trice'
$temp = Join-Path ([IO.Path]::GetTempPath()) ("trice-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force $temp | Out-Null

function Get-ReleaseFile($name) {
    $target = Join-Path $temp $name
    if (Test-Path $release) {
        Copy-Item (Join-Path $release $name) $target
    } else {
        Invoke-WebRequest "$release/$name" -OutFile $target -UseBasicParsing
    }
    $target
}

try {
    Write-Host 'Downloading Trice...'
    $zip = Get-ReleaseFile $asset
    $expected = ((Get-Content (Get-ReleaseFile "$asset.sha256") -Raw).Trim() -split '\s+')[0]
    $actual = (Get-FileHash $zip -Algorithm SHA256).Hash
    if ($actual -ne $expected) { throw "The download is damaged (SHA-256 mismatch). Try again." }

    # A running Trice holds its files open.
    $existing = Join-Path $dir 'trice.exe'
    if (Test-Path $existing) { & $existing stop | Out-Null }

    New-Item -ItemType Directory -Force $dir | Out-Null
    Expand-Archive $zip -DestinationPath $dir -Force
    Write-Host "Installed in $dir"

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $userPath) { $userPath = '' }
    if (($userPath -split ';') -notcontains $dir) {
        [Environment]::SetEnvironmentVariable('Path', ($userPath.TrimEnd(';') + ";$dir").TrimStart(';'), 'User')
        $env:Path = "$env:Path;$dir"
        Write-Host 'Added Trice to your PATH. New terminals know the trice command.'
    }
} finally {
    Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
}

if ($env:TRICE_NO_ONBOARD -ne '1') {
    Write-Host ''
    & (Join-Path $dir 'trice.exe') onboard
}
