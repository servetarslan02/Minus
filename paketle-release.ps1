# Minus — Temiz Taşınabilir Release ZIP Paketleyici (Kişisel veri içermez)
# Sürüm, app-rust/Cargo.toml içindeki workspace sürümünden okunur. release.yml de bu betiği çağırır.
param(
    [string]$ExePath = ""
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $Root

if (-not $ExePath) { $ExePath = Join-Path $Root "app-rust\target\release\Minus.exe" }
if (-not (Test-Path $ExePath)) {
    throw "Minus.exe bulunamadı ($ExePath). Önce kurulum.ps1 ile derleyin."
}
$cargoToml = Get-Content "$Root\app-rust\Cargo.toml" -Raw -Encoding UTF8
if ($cargoToml -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
    throw "Sürüm app-rust/Cargo.toml içinde bulunamadı."
}
$Version = "v$($Matches[1])"

$OutDir = Join-Path $Root "release"
$Stage = Join-Path $OutDir "Minus-$Version"
$ZipPath = Join-Path $OutDir "Minus-$Version-win64.zip"

if (Test-Path $Stage) { Remove-Item $Stage -Recurse -Force }
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }

New-Item -ItemType Directory -Path "$Stage\data\memory","$Stage\data\sohbet","$Stage\data\notlar","$Stage\data\veri","$Stage\logs" -Force | Out-Null

Copy-Item $ExePath "$Stage\Minus.exe"
& "$Root\araclar-indir.ps1"
New-Item -ItemType Directory -Path "$Stage\tools\ast-grep" -Force | Out-Null
Copy-Item "$Root\tools\ast-grep\ast-grep.exe" "$Stage\tools\ast-grep\"
foreach ($optRoot in @("README.md", "LICENSE")) {
    $srcOpt = Join-Path $Root $optRoot
    if (Test-Path $srcOpt) { Copy-Item $srcOpt "$Stage\" }
}
if (Test-Path "$Root\data\beceriler") {
    Copy-Item "$Root\data\beceriler" "$Stage\data\beceriler" -Recurse
    Get-ChildItem "$Stage\data\beceriler" -Recurse -Force -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -in @("__pycache__", ".ruff_cache") -or $_.Extension -eq ".pyc" -or $_.Name -like "test_*.py" } |
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
}

if (Test-Path "$Root\data\AGENTS.md") {
    Copy-Item "$Root\data\AGENTS.md" "$Stage\data\"
}
# Canlı ayar dosyaları hiç kopyalanmaz: yoksa uygulama güvenli varsayılanları kullanır.
foreach ($exPair in @(
    @{ src = "data\mcps.example.json"; dst = "data\mcps.json" },
    @{ src = "data\modeller.example.ini"; dst = "data\modeller.ini" },
    @{ src = "data\qwen4.example.yaml"; dst = "data\qwen4.yaml" },
    @{ src = "data\kurallar.example.md"; dst = "data\kurallar.md" }
)) {
    $srcEx = Join-Path $Root $exPair.src
    if (Test-Path $srcEx) {
        Copy-Item $srcEx (Join-Path $Stage $exPair.dst)
    }
}
foreach ($veriFile in @("esanlam_sozcu.json", "takma_adlar.json", "unity_araclar.json")) {
    $srcVeri = Join-Path "$Root\data\veri" $veriFile
    if (Test-Path $srcVeri) {
        Copy-Item $srcVeri "$Stage\data\veri\$veriFile"
    }
}

# Fail-closed gizli veri kapısı: staging alanında yasaklı dosya veya dolu API anahtarı varsa paketlemeyi durdur
$forbiddenFiles = @("auth.json", "cloud-providers.json", "minus-memory.db", "web-session.db", "session.db")
foreach ($ff in $forbiddenFiles) {
    $found = Get-ChildItem -Path $Stage -Recurse -File -Filter $ff -ErrorAction SilentlyContinue
    if ($found) {
        Remove-Item $Stage -Recurse -Force -ErrorAction SilentlyContinue
        throw "GÜVENLİK ENGELİ: Release staging alanında yasaklı dosya bulundu: $($found.FullName)"
    }
}
$secretKeys = @("api_key", "cf_api_token", "cf_account_id", "api_keys")
$tokenPattern = 'sk-[A-Za-z0-9_-]{12,}|AIza[0-9A-Za-z_-]{20,}|ghp_[0-9A-Za-z]{20,}|jvs_[0-9A-Za-z_-]{12,}|AKIA[0-9A-Z]{16}'
$textExts = @(".json", ".ini", ".yaml", ".yml", ".toml", ".env", ".txt", ".md", ".ps1", ".py", ".js", ".mjs", ".cjs", ".ts", ".cfg", ".conf")

function Test-JsonForSecrets($node, $filePath) {
    if ($null -eq $node) { return }
    if ($node -is [System.Collections.IDictionary]) {
        foreach ($entry in $node.GetEnumerator()) {
            $k = [string]$entry.Key
            $val = $entry.Value
            if ($secretKeys -contains $k) {
                if (($val -is [string] -and -not [string]::IsNullOrWhiteSpace($val)) -or
                    ($val -is [System.Collections.IList] -and $val.Count -gt 0)) {
                    Remove-Item $Stage -Recurse -Force -ErrorAction SilentlyContinue
                    throw "GÜVENLİK ENGELİ: $filePath içinde dolu gizli alan ('$k') tespit edildi!"
                }
            }
            Test-JsonForSecrets $val $filePath
        }
    } elseif ($node -is [pscustomobject]) {
        foreach ($prop in $node.PSObject.Properties) {
            $k = $prop.Name
            $val = $prop.Value
            if ($secretKeys -contains $k) {
                if (($val -is [string] -and -not [string]::IsNullOrWhiteSpace($val)) -or
                    ($val -is [array] -and $val.Count -gt 0)) {
                    Remove-Item $Stage -Recurse -Force -ErrorAction SilentlyContinue
                    throw "GÜVENLİK ENGELİ: $filePath içinde dolu gizli alan ('$k') tespit edildi!"
                }
            }
            Test-JsonForSecrets $val $filePath
        }
    } elseif ($node -is [System.Collections.IEnumerable] -and -not ($node -is [string])) {
        foreach ($item in $node) {
            Test-JsonForSecrets $item $filePath
        }
    }
}

Get-ChildItem -Path "$Stage\data" -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object {
    $fp = $_.FullName
    if ($_.Extension -eq ".json") {
        try {
            $obj = Get-Content $fp -Raw -Encoding UTF8 | ConvertFrom-Json
            Test-JsonForSecrets $obj $fp
        } catch [System.ArgumentException] {
            # JSON olmayan / bozuk şablon dışı dosya
        }
    }
    if ($textExts -contains $_.Extension.ToLowerInvariant()) {
        $content = Get-Content $fp -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
        if ($content -and $content -match $tokenPattern) {
            Remove-Item $Stage -Recurse -Force -ErrorAction SilentlyContinue
            throw "GÜVENLİK ENGELİ: $fp içinde API anahtarı / token deseni tespit edildi!"
        }
    }
}

Compress-Archive -Path "$Stage\*" -DestinationPath $ZipPath -Force
Remove-Item $Stage -Recurse -Force

$mb = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)
Write-Host "Hazır: $ZipPath ($mb MB) — kişisel veri, hafıza, sohbet ve şifre içermez." -ForegroundColor Green
