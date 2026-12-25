# Runs VION Chat in the background at every Windows login. Undo: server\uninstall.ps1
$name = 'VION Chat'
$start = Join-Path $PSScriptRoot 'start.ps1'
$user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$start`""
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName $name -Action $action -Trigger $trigger -Settings $settings -Force -ErrorAction Stop | Out-Null
& "$PSScriptRoot\stop.ps1" # so an update takes effect
Start-Sleep -Seconds 1
Start-ScheduledTask -TaskName $name
Write-Host 'VION Chat jalan di http://localhost:8787'
