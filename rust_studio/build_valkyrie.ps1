param([switch]$Deploy)
$tcRoot = "$env:LOCALAPPDATA\PCDoctorStudio\toolchain"
$mingwBin = Get-ChildItem -Path $tcRoot -Filter "x86_64-w64-mingw32-clang.exe" -Recurse | Select-Object -First 1
$env:PATH = "$($mingwBin.DirectoryName);$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\PCDoctorStudio\cargo_target"
Set-Location "P:\Analizador de pc\rust_studio"
cargo build --release 2>&1 | Where-Object { $_ -match '^(error|warning)|-->|^\s+\|' -or $_ -match 'Finished' } | Select-Object -First 80
if ($LASTEXITCODE -ne 0) { Write-Host "BUILD_FAILED"; exit 1 }
if (-not $Deploy) { Write-Host "BUILD_OK"; exit 0 }
try { Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:8595/api/window/quit" -TimeoutSec 2 -ErrorAction SilentlyContinue | Out-Null } catch {}
Start-Sleep -Seconds 1
$src = "$env:CARGO_TARGET_DIR\release\valkyrie_studio.exe"
$dst = "P:\Analizador de pc\valkyrie_studio.exe"
$old = "P:\Analizador de pc\valkyrie_studio.old.exe"
Remove-Item -Force $old -ErrorAction SilentlyContinue
try { Copy-Item -Force $src $dst -ErrorAction Stop; Write-Host "COPIED_DIRECTLY" }
catch { Move-Item -Force $dst $old -ErrorAction Stop; Copy-Item -Force $src $dst -ErrorAction Stop; Write-Host "REPLACED_VIA_RENAME" }
$info = Get-Item $dst
$hasAdmin = Select-String -Path $dst -Pattern "requireAdministrator" -Quiet
Write-Host "DEPLOYED: $($info.FullName) | Size: $([math]::Round($info.Length/1MB,2)) MB | Admin: $hasAdmin"
