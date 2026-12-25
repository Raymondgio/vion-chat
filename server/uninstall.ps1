# Stops VION Chat and removes it from Windows login. Chats in data\ are kept.
& "$PSScriptRoot\stop.ps1"
Unregister-ScheduledTask -TaskName 'VION Chat' -Confirm:$false
