# Installs Trice for this user on Windows, then sets it up:
#
#   irm https://raw.githubusercontent.com/AlxcBTW/trice/main/install.ps1 | iex
#
# It downloads the newest release into %LOCALAPPDATA%\Programs\Trice,
# checks its SHA-256, adds the folder to this user's PATH and starts
# `trice onboard`. No administrator rights are needed.
#
# The new version is unpacked next to the install and swapped in only when
# that worked, so a locked file never leaves old and new files mixed.
#
# The newest release may be a pre-release: GitHub's /releases/latest skips
# those, so a stable release is preferred and the newest pre-release is
# taken when there is none.
#
# For testing: TRICE_RELEASE points at another folder or address with the
# release files, and TRICE_NO_ONBOARD=1 skips onboarding.

# The whole script runs in a script block, so that with `| iex` nothing of it
# (preferences, variables, functions) stays behind in the user's session.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'AlxcBTW/trice'
    $installFailed = $false
    $asset = 'trice-windows-x64.zip'
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Trice'
    $stage = "$dir.new"
    $aside = "$dir.old"
    $temp = Join-Path ([IO.Path]::GetTempPath()) ("trice-" + [guid]::NewGuid())

    # Where the release files are: the newest stable release, else the newest
    # pre-release, else (when GitHub's API does not answer) the latest stable.
    function Get-ReleaseBase {
        if ($env:TRICE_RELEASE) { return $env:TRICE_RELEASE }
        foreach ($path in 'releases/latest', 'releases?per_page=1') {
            try {
                $found = @(Invoke-RestMethod "https://api.github.com/repos/$repo/$path" -Headers @{ 'User-Agent' = 'trice-install' })
                if ($found.Count -gt 0 -and $found[0].tag_name) {
                    return "https://github.com/$repo/releases/download/$($found[0].tag_name)"
                }
            } catch { }
        }
        "https://github.com/$repo/releases/latest/download"
    }

    function Get-ReleaseFile($name) {
        $target = Join-Path $temp $name
        if (Test-Path $release) {
            Copy-Item (Join-Path $release $name) $target
        } else {
            Invoke-WebRequest "$release/$name" -OutFile $target -UseBasicParsing
        }
        $target
    }

    # The size of the download in MB, or nothing when it cannot be told.
    function Get-ReleaseSize($name) {
        if (Test-Path $release) { return $null }
        try {
            $length = (Invoke-WebRequest "$release/$name" -Method Head -UseBasicParsing).Headers['Content-Length']
            if ($length) { return [int][math]::Round([int64]@($length)[0] / 1e6) }
        } catch { }
        $null
    }

    # What the install was doing, for the error message.
    $what = 'downloading'
    try {
        $release = Get-ReleaseBase
        New-Item -ItemType Directory -Force $temp | Out-Null

        $size = Get-ReleaseSize $asset
        if ($size) { Write-Host "Downloading Trice ($size MB)..." } else { Write-Host 'Downloading Trice...' }
        $zip = Get-ReleaseFile $asset
        $expected = ((Get-Content (Get-ReleaseFile "$asset.sha256") -Raw).Trim() -split '\s+')[0]

        $what = 'checking the download'
        $actual = (Get-FileHash $zip -Algorithm SHA256).Hash
        if ($actual -ne $expected) { throw 'The download is damaged (SHA-256 mismatch). Run the command again.' }
        Write-Host 'Verified.'

        # A running Trice holds its files open.
        $existing = Join-Path $dir 'trice.exe'
        if (Test-Path $existing) { & $existing stop | Out-Null }

        # Unpack next to the install, never over it: a locked file would stop
        # the unpacking half way and leave old and new files mixed.
        $what = 'unpacking the archive'
        Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force (Split-Path $dir) | Out-Null
        Expand-Archive $zip -DestinationPath $stage -Force
        if (-not (Test-Path (Join-Path $stage 'trice.exe'))) { throw 'The archive holds no trice.exe.' }

        # The old folder steps aside, the new one steps in, the old one is
        # deleted. If a step fails, the old folder comes back.
        $what = 'replacing the old version (is Trice still running?)'
        Remove-Item $aside -Recurse -Force -ErrorAction SilentlyContinue
        $movedAside = $false
        try {
            if (Test-Path $dir) {
                Rename-Item $dir (Split-Path $aside -Leaf)
                $movedAside = $true
            }
            Rename-Item $stage (Split-Path $dir -Leaf)
        } catch {
            if ($movedAside -and -not (Test-Path $dir)) {
                Rename-Item $aside (Split-Path $dir -Leaf) -ErrorAction SilentlyContinue
            }
            throw
        }
        Remove-Item $aside -Recurse -Force -ErrorAction SilentlyContinue

        $what = 'updating the PATH'
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        if (-not $userPath) { $userPath = '' }
        if (($userPath -split ';') -notcontains $dir) {
            [Environment]::SetEnvironmentVariable('Path', ($userPath.TrimEnd(';') + ";$dir").TrimStart(';'), 'User')
            $env:Path = "$env:Path;$dir"
            Write-Host 'Added Trice to your PATH. New terminals know the trice command.'
        }
        Write-Host "Trice is installed in $dir"
    } catch {
        Write-Host "Install failed while $what`: $($_.Exception.Message)" -ForegroundColor Yellow
        if ($what -eq 'downloading') {
            Write-Host 'Check your internet connection and run the command again.'
        } else {
            Write-Host 'A previous version, if there was one, is still in place. Run the command again.'
        }
        $installFailed = $true
    } finally {
        Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
        Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
    }

    # `return`, not `exit`: with `| iex` this runs inside the user's own terminal.
    if ($installFailed) { return }

    if ($env:TRICE_NO_ONBOARD -ne '1') {
        Write-Host ''
        Write-Host 'Next: a setup of about 3 minutes (speech model, microphone, a model for answers).'
        & (Join-Path $dir 'trice.exe') onboard
    }
}
