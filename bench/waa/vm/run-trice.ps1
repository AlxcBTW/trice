# Runs `trice do` on the task in C:\trice-run\task.txt, with the key and model
# from files next to it, and writes result.json when Trice has ended or the
# cap has passed. Started in the background by the Windows Agent Arena agent
# (bench/waa/agent/agent.py) inside the logged-in desktop session. Prints
# nothing that could hold the key.
param([int]$CapSeconds = 600)
$ErrorActionPreference = 'Continue'
$dir = 'C:\trice-run'
$exe = 'C:\trice\trice.exe'
$started = Get-Date

function Quote([string]$s) { '"' + (($s -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"' }

# Every task starts as a first-time user: drop the log and what Trice learned.
# The compiled verbs stay, they cost a minute to build.
$trice = Join-Path $env:APPDATA 'Trice'
if (Test-Path $trice) {
    Get-ChildItem $trice -Force | Where-Object { $_.Name -ne 'compiled' } | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
}

$task = (Get-Content "$dir\task.txt" -Raw -Encoding UTF8).Trim()
$env:TRICE_MODEL = (Get-Content "$dir\model.txt" -Raw).Trim()
$env:ANTHROPIC_API_KEY = (Get-Content "$dir\key.txt" -Raw).Trim()
# The in-house bench's setting: ask first, and say yes to every consent.
$env:TRICE_AUTONOMY = 'ask'
Set-Content -Path "$dir\yes.txt" -Value ((1..40 | ForEach-Object { 'yes' }) -join "`n") -Encoding ASCII

$p = Start-Process -FilePath $exe -ArgumentList ('do ' + (Quote $task)) `
    -RedirectStandardInput "$dir\yes.txt" -RedirectStandardOutput "$dir\out.txt" -RedirectStandardError "$dir\err.txt" `
    -WindowStyle Hidden -PassThru
$null = $p.Handle
$env:ANTHROPIC_API_KEY = ''
$timedOut = $false
if (-not $p.WaitForExit($CapSeconds * 1000)) {
    $timedOut = $true
    & taskkill.exe /F /T /PID $p.Id | Out-Null
    Start-Sleep -Seconds 2
}
$code = if ($timedOut) { -1 } else { $p.ExitCode }
Remove-Item -Force -ErrorAction SilentlyContinue "$dir\key.txt"
Copy-Item -Force (Join-Path $trice 'log.jsonl') "$dir\log.jsonl" -ErrorAction SilentlyContinue
$result = @{ exit_code = $code; timed_out = $timedOut; seconds = [int]((Get-Date) - $started).TotalSeconds }
# Written last and atomically: the agent waits for this file.
($result | ConvertTo-Json -Compress) | Set-Content -Path "$dir\result.tmp" -Encoding ASCII
Move-Item -Force "$dir\result.tmp" "$dir\result.json"
