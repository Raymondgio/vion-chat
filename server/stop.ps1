# Stops VION Chat until the next login or server\install.ps1. Chats are kept.
Stop-ScheduledTask -TaskName 'VION Chat' -ErrorAction SilentlyContinue
# Stopping the task leaves its processes running, so end them too: first the restarter, then the server.
$exe = Join-Path (Split-Path $PSScriptRoot -Parent) 'bin\vion-chat.exe'
# server.mjs is the earlier Node.js server, still running during the first update.
foreach ($match in "$PSScriptRoot\start.ps1", "$PSScriptRoot\server.mjs", $exe) {
    Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe' OR Name = 'node.exe' OR Name = 'vion-chat.exe'" |
        Where-Object { $_.ProcessId -ne $PID -and $_.CommandLine -and $_.CommandLine.Contains($match) } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
}
