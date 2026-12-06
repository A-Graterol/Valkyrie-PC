# Firma digital de Valkyrie-PC (para distribución comercial sin alertas de SmartScreen)
# Uso con certificado EV/OV (.pfx): .\Sign-Valkyrie-PC.ps1 -PfxPath "cert.pfx" -Password "tu_clave"
param(
    [string]$TargetExe = "P:\Analizador de pc\valkyrie_studio.exe",
    [string]$PfxPath = "",
    [string]$Password = "",
    [string]$TimestampUrl = "http://timestamp.digicert.com"
)

$ErrorActionPreference = "Stop"
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Filter "signtool.exe" -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match 'x64' } | Select-Object -First 1

if (-not $signtool) {
    Write-Host "⚠️ signtool.exe no encontrado (instala Windows 10/11 SDK para firmar binarios)." -ForegroundColor Yellow
    exit 1
}

if (-not $PfxPath) {
    Write-Host "ℹ️ Proporciona -PfxPath con tu certificado Code Signing (.pfx) para firmar: $TargetExe" -ForegroundColor Cyan
    exit 0
}

& $signtool.FullName sign /fd SHA256 /tr $TimestampUrl /td SHA256 /f $PfxPath /p $Password $TargetExe
Write-Host "✅ Binario firmado correctamente: $TargetExe" -ForegroundColor Green
