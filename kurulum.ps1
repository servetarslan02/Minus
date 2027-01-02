# Minus — Tek Komutla Kurulum ve Derleme Betiği (Windows PowerShell)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $Root

Write-Host "==> 1/4 Klasörler, varsayılan ayarlar ve hazır programlar hazırlanıyor..." -ForegroundColor Cyan
foreach ($dir in @("data\memory", "data\sohbet", "data\notlar", "data\veri", "logs")) {
    $full = Join-Path $Root $dir
    if (-not (Test-Path $full)) { New-Item -ItemType Directory -Path $full -Force | Out-Null }
}

$templates = @(
    @{ src = "data\mcps.example.json"; dst = "data\mcps.json" },
    @{ src = "data\modeller.example.ini"; dst = "data\modeller.ini" },
    @{ src = "data\qwen4.example.yaml"; dst = "data\qwen4.yaml" },
    @{ src = "data\kurallar.example.md"; dst = "data\kurallar.md" }
)
foreach ($t in $templates) {
    $dstPath = Join-Path $Root $t.dst
    if (-not (Test-Path $dstPath)) {
        Copy-Item (Join-Path $Root $t.src) $dstPath
        Write-Host "    Oluşturuldu: $($t.dst)" -ForegroundColor DarkGray
    }
}

& "$Root\araclar-indir.ps1"

# Tarayıcı (Playwright) ve 3B (Sculta) araçları
Push-Location (Join-Path $Root "araclar\npm")
npm ci
if ($LASTEXITCODE -ne 0) { throw "araç paketleri kurulamadı (kod: $LASTEXITCODE)" }
Pop-Location

Write-Host "==> 2/4 Arayüz bağımlılıkları yükleniyor ve derleniyor (React + Vite)..." -ForegroundColor Cyan
Push-Location (Join-Path $Root "app-rust\ui")
if (Test-Path "package-lock.json") {
    npm ci
} else {
    npm install
}
if ($LASTEXITCODE -ne 0) { throw "npm bağımlılık yüklemesi başarısız oldu (kod: $LASTEXITCODE)" }
npm run build
if ($LASTEXITCODE -ne 0) { throw "npm run build başarısız oldu (kod: $LASTEXITCODE)" }
Pop-Location

Write-Host "==> 3/4 Rust uygulaması derleniyor (Minus.exe)..." -ForegroundColor Cyan
Push-Location (Join-Path $Root "app-rust")
cargo build --release --locked --bin Minus
if ($LASTEXITCODE -ne 0) { throw "cargo build başarısız oldu (kod: $LASTEXITCODE)" }
Copy-Item ".\target\release\Minus.exe" (Join-Path $Root "Minus.exe") -Force
Pop-Location

Write-Host "==> 4/4 Kurulum tamamlandı! Başlatmak için:" -ForegroundColor Green
Write-Host "    .\Minus.exe" -ForegroundColor White
