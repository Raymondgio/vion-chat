# Starts LM Studio's local server and VION Chat, and restarts VION Chat if it stops.
$mutex = New-Object Threading.Mutex($false, 'Local\VionChat')
try { if (-not $mutex.WaitOne(0)) { exit } } catch [Threading.AbandonedMutexException] { } # already running
$root = Split-Path $PSScriptRoot -Parent
$log = Join-Path $root 'data\server.log'
New-Item -ItemType Directory -Force (Join-Path $root 'data') | Out-Null
$lms = Join-Path $env:USERPROFILE '.lmstudio\bin\lms.exe'
if (-not (Test-Path $lms)) { $lms = (Get-Command lms -ErrorAction SilentlyContinue).Source }
while ($true) {
    if ($lms) { & $lms server start *> $null }
    if ((Test-Path $log) -and (Get-Item $log).Length -gt 5MB) { Remove-Item $log }
    cmd /c "node --disable-warning=ExperimentalWarning `"$root\server\server.mjs`" >> `"$log`" 2>&1"
    Start-Sleep -Seconds 10
}
