# Stops VION Chat and removes it from Windows login. Chats in data\ are kept.
Stop-ScheduledTask -TaskName 'VION Chat' -ErrorAction SilentlyContinue
Unregister-ScheduledTask -TaskName 'VION Chat' -Confirm:$false
Get-CimInstance Win32_Process -Filter "Name = 'node.exe'" |
    Where-Object { $_.CommandLine -like "*$PSScriptRoot\server.mjs*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId }
