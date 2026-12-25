# Minus — Temiz Taşınabilir Release ZIP Paketleyici (Kişisel veri içermez)
param(
    [string]$Version = "v1.0.0"
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $Root

if (-not (Test-Path "$Root\Minus.exe")) {
    throw "Minus.exe bulunamadı. Önce cargo build --release --offline --bin Minus ile derleyin."
}

$OutDir = Join-Path $Root "release"
$Stage = Join-Path $OutDir "Minus-$Version"
$ZipPath = Join-Path $OutDir "Minus-$Version-win64.zip"

if (Test-Path $Stage) { Remove-Item $Stage -Recurse -Force }
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }

New-Item -ItemType Directory -Path "$Stage\data\memory","$Stage\data\sohbet","$Stage\data\notlar","$Stage\data\veri","$Stage\logs" -Force | Out-Null

Copy-Item "$Root\Minus.exe" "$Stage\Minus.exe"
Copy-Item "$Root\README.md","$Root\LICENSE","$Root\kurulum.ps1" "$Stage\"
Copy-Item "$Root\data\beceriler" "$Stage\data\beceriler" -Recurse
Copy-Item "$Root\data\AGENTS.md","$Root\data\embed-config.json","$Root\data\memory-extract-config.json","$Root\data\tarayici-ayar.json" "$Stage\data\"
Copy-Item "$Root\data\mcps.example.json" "$Stage\data\mcps.json"
Copy-Item "$Root\data\modeller.example.ini" "$Stage\data\modeller.ini"
Copy-Item "$Root\data\qwen4.example.yaml" "$Stage\data\qwen4.yaml"
Copy-Item "$Root\data\kurallar.example.md" "$Stage\data\kurallar.md"
Copy-Item "$Root\data\veri\arac-envanteri.md","$Root\data\veri\esanlam_sozcu.json","$Root\data\veri\takma_adlar.json","$Root\data\veri\unity_araclar.json" "$Stage\data\veri\"

Compress-Archive -Path "$Stage\*" -DestinationPath $ZipPath -Force
Remove-Item $Stage -Recurse -Force

$mb = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)
Write-Host "Hazır: $ZipPath ($mb MB) — kişisel veri, hafıza, sohbet ve şifre içermez." -ForegroundColor Green
