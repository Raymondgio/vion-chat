# Stops VION Chat until the next login or server\install.ps1. Chats are kept.
Stop-ScheduledTask -TaskName 'VION Chat' -ErrorAction SilentlyContinue
# Stopping the task leaves its processes running, so end them too: first the restarter, then the server.
foreach ($script in 'start.ps1', 'server.mjs') {
    Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe' OR Name = 'node.exe'" |
        Where-Object { $_.ProcessId -ne $PID -and $_.CommandLine -and $_.CommandLine.Contains("$PSScriptRoot\$script") } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
}
