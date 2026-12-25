# Empaquetador de distribución para Valkyrie-PC (Portable ZIP + Instalador)
$ErrorActionPreference = "Stop"
$root = "P:\Analizador de pc"
$dist = Join-Path $root "dist"
$stage = Join-Path $dist "stage_portable"
$zipOut = Join-Path $dist "Valkyrie-PC-v10.0-Portable.zip"

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path (Join-Path $stage "ui") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $stage "data") | Out-Null

Copy-Item -Force (Join-Path $root "valkyrie_studio.exe") (Join-Path $stage "valkyrie_studio.exe")
Copy-Item -Force (Join-Path $root "ui\index.html") (Join-Path $stage "ui\index.html")
Copy-Item -Force (Join-Path $root "ui\styles.css") (Join-Path $stage "ui\styles.css")
Copy-Item -Force (Join-Path $root "ui\app.js") (Join-Path $stage "ui\app.js")
Copy-Item -Force (Join-Path $root "ui\valkyrie_logo.png") (Join-Path $stage "ui\valkyrie_logo.png")
Copy-Item -Force (Join-Path $root "ui\valkyrie_pc.ico") (Join-Path $stage "ui\valkyrie_pc.ico")
New-Item -ItemType Directory -Force -Path (Join-Path $stage "ui\icons") | Out-Null
Copy-Item -Force (Join-Path $root "ui\icons\*.svg") (Join-Path $stage "ui\icons\")
Copy-Item -Force (Join-Path $dist "Install-Valkyrie-PC.ps1") (Join-Path $stage "Install-Valkyrie-PC.ps1")
Copy-Item -Force (Join-Path $dist "Instalar-Valkyrie-PC.bat") (Join-Path $stage "Instalar-Valkyrie-PC.bat")

if (Test-Path $zipOut) { Remove-Item -Force $zipOut }
Compress-Archive -Path "$stage\*" -DestinationPath $zipOut -CompressionLevel Optimal
Remove-Item -Recurse -Force $stage

$z = Get-Item $zipOut
Write-Host "PORTABLE_ZIP_READY: $($z.FullName) | Size: $([math]::Round($z.Length/1MB,2)) MB"
