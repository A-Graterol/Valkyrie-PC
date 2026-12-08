# Instalador Universal de Valkyrie-PC (para cualquier PC con Windows 10/11 x64)
param(
    [string]$InstallDir = "$env:ProgramFiles\Valkyrie-PC",
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

# Auto-elevar a Administrador si no lo es
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    $argList = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -InstallDir `"$InstallDir`""
    if ($Uninstall) { $argList += " -Uninstall" }
    Start-Process powershell.exe -Verb RunAs -ArgumentList $argList
    exit 0
}

$regKey = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Valkyrie-PC"
$desktopLnk = Join-Path ([Environment]::GetFolderPath("CommonDesktopDirectory")) "Valkyrie-PC.lnk"
$startMenuDir = Join-Path ([Environment]::GetFolderPath("CommonPrograms")) "Valkyrie-PC"

if ($Uninstall) {
    Write-Host "Desinstalando Valkyrie-PC..." -ForegroundColor Yellow
    Get-Process -Name "valkyrie_studio" -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 600
    Remove-Item -Force $desktopLnk -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $startMenuDir -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $InstallDir -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $regKey -ErrorAction SilentlyContinue
    Write-Host "Valkyrie-PC desinstalado correctamente." -ForegroundColor Green
    exit 0
}

Write-Host "=============================================" -ForegroundColor Cyan
Write-Host "   INSTALADOR UNIVERSAL DE VALKYRIE-PC v8.3  " -ForegroundColor Cyan
Write-Host "=============================================" -ForegroundColor Cyan

$srcRoot = Split-Path -Parent $PSCommandPath
if (-not (Test-Path (Join-Path $srcRoot "valkyrie_studio.exe"))) {
    $srcRoot = Split-Path -Parent $srcRoot
}

New-Item -ItemType Directory -Force -Path (Join-Path $InstallDir "ui") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $InstallDir "data") | Out-Null

Copy-Item -Force (Join-Path $srcRoot "valkyrie_studio.exe") (Join-Path $InstallDir "valkyrie_studio.exe")
Copy-Item -Force (Join-Path $srcRoot "ui\index.html") (Join-Path $InstallDir "ui\index.html")
Copy-Item -Force (Join-Path $srcRoot "ui\styles.css") (Join-Path $InstallDir "ui\styles.css")
Copy-Item -Force (Join-Path $srcRoot "ui\app.js") (Join-Path $InstallDir "ui\app.js")
Copy-Item -Force (Join-Path $srcRoot "ui\valkyrie_logo.png") (Join-Path $InstallDir "ui\valkyrie_logo.png")
Copy-Item -Force (Join-Path $srcRoot "ui\valkyrie_pc.ico") (Join-Path $InstallDir "ui\valkyrie_pc.ico")
if (Test-Path (Join-Path $srcRoot "ui\icons")) {
    New-Item -ItemType Directory -Force -Path (Join-Path $InstallDir "ui\icons") | Out-Null
    Copy-Item -Force (Join-Path $srcRoot "ui\icons\*.svg") (Join-Path $InstallDir "ui\icons\")
}
Copy-Item -Force $PSCommandPath (Join-Path $InstallDir "Uninstall-Valkyrie-PC.ps1")

$exe = Join-Path $InstallDir "valkyrie_studio.exe"
$ico = Join-Path $InstallDir "ui\valkyrie_pc.ico"

# Accesos directos en Escritorio y Menú Inicio
$wsh = New-Object -ComObject WScript.Shell
$sc1 = $wsh.CreateShortcut($desktopLnk)
$sc1.TargetPath = $exe
$sc1.WorkingDirectory = $InstallDir
$sc1.IconLocation = "$ico,0"
$sc1.Description = "Valkyrie-PC — Suite Universal de Optimización y Diagnóstico"
$sc1.Save()

New-Item -ItemType Directory -Force -Path $startMenuDir | Out-Null
$sc2 = $wsh.CreateShortcut((Join-Path $startMenuDir "Valkyrie-PC.lnk"))
$sc2.TargetPath = $exe
$sc2.WorkingDirectory = $InstallDir
$sc2.IconLocation = "$ico,0"
$sc2.Save()

# Registro en Agregar o Quitar Programas
New-Item -Path $regKey -Force | Out-Null
Set-ItemProperty -Path $regKey -Name "DisplayName" -Value "Valkyrie-PC"
Set-ItemProperty -Path $regKey -Name "DisplayVersion" -Value "8.3.0"
Set-ItemProperty -Path $regKey -Name "Publisher" -Value "Valkyrie Software"
Set-ItemProperty -Path $regKey -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $regKey -Name "DisplayIcon" -Value $ico
Set-ItemProperty -Path $regKey -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\Uninstall-Valkyrie-PC.ps1`" -Uninstall"
Set-ItemProperty -Path $regKey -Name "EstimatedSize" -Type DWord -Value 4096

Write-Host "`n✅ Valkyrie-PC instalado en: $InstallDir" -ForegroundColor Green
Write-Host "Iniciando Valkyrie-PC..." -ForegroundColor Cyan
Start-Process $exe
