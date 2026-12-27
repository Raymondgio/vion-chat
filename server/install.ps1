# Runs VION Chat in the background at every Windows login. Undo: server\uninstall.ps1
$ErrorActionPreference = 'Stop'
$name = 'VION Chat'
# The server is built by GitHub Actions; download it before stopping the running one.
$bin = Join-Path (Split-Path $PSScriptRoot -Parent) 'bin'
$exe = Join-Path $bin 'vion-chat.exe'
New-Item -ItemType Directory -Force $bin | Out-Null
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$ProgressPreference = 'SilentlyContinue'
$new = Join-Path $bin 'vion-chat.new.exe'
Invoke-WebRequest -UseBasicParsing 'https://github.com/Raymondgio/vion-chat/releases/download/server/vion-chat.exe' -OutFile $new
$start = Join-Path $PSScriptRoot 'start.ps1'
$user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$start`""
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName $name -Action $action -Trigger $trigger -Settings $settings -Force -ErrorAction Stop | Out-Null
# A copy of the chats from before the update, next to the daily ones.
& $new backup
if ($LASTEXITCODE -ne 0) { throw 'Backup gagal, update dibatalkan. VION Chat tetap jalan.' }
& "$PSScriptRoot\stop.ps1" # so an update takes effect
Start-Sleep -Seconds 1
Move-Item -Force $new $exe
Start-ScheduledTask -TaskName $name
Write-Host 'VION Chat jalan di http://localhost:8787'
