# Gives the server a public HTTPS address (Tailscale Funnel) and writes it to docs\config.js.
# Undo: tailscale funnel --https=443 off
$ErrorActionPreference = 'Stop'
$health = Invoke-RestMethod 'http://localhost:8787/api/health'
if ($health.setup) { throw 'Buat password dulu di http://localhost:8787, baru jalankan script ini.' }
$tailscale = (Get-Command tailscale -ErrorAction SilentlyContinue).Source
if (-not $tailscale) { $tailscale = 'C:\Program Files\Tailscale\tailscale.exe' }
& $tailscale funnel --bg 8787
if ($LASTEXITCODE) { throw 'Tailscale Funnel belum aktif. Ikuti link di atas, lalu jalankan lagi.' }
$url = 'https://' + (& $tailscale status --json | ConvertFrom-Json).Self.DNSName.TrimEnd('.')
$file = Join-Path (Split-Path $PSScriptRoot -Parent) 'docs\config.js'
$text = "// Public address of the VION Chat server on the laptop (Tailscale Funnel).`nwindow.VION_API = '$url';`n"
[IO.File]::WriteAllText($file, $text)
Write-Host "URL server: $url"
Write-Host 'Terakhir: commit dan push docs\config.js supaya HP memakai alamat ini.'
