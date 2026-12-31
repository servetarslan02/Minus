# Minus'un kullandığı hazır programları resmi GitHub sürümlerinden indirir ve sağlama toplamıyla doğrular.
# kurulum.ps1 ve release.yml çağırır; doğru sürüm zaten kuruluysa hiçbir şey yapmaz.
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path

$Version = "0.51.4"
$Sha256 = "815abb95d923b4468dc5cae419b8e5af337de2622711cff51545539294114295"
$Dir = Join-Path $Root "tools\ast-grep"
$Exe = Join-Path $Dir "ast-grep.exe"

if ((Test-Path $Exe) -and ((& $Exe --version) -match [regex]::Escape($Version))) {
    Write-Host "    ast-grep $Version hazır." -ForegroundColor DarkGray
    return
}

$Tmp = Join-Path ([IO.Path]::GetTempPath()) "minus-ast-grep-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $Tmp, $Dir -Force | Out-Null
try {
    $Zip = Join-Path $Tmp "ast-grep.zip"
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -UseBasicParsing -OutFile $Zip `
        "https://github.com/ast-grep/ast-grep/releases/download/$Version/app-x86_64-pc-windows-msvc.zip"
    $actual = (Get-FileHash $Zip -Algorithm SHA256).Hash
    if ($actual -ne $Sha256) { throw "ast-grep sağlama toplamı tutmuyor: $actual" }
    Expand-Archive $Zip -DestinationPath $Tmp
    Copy-Item (Join-Path $Tmp "ast-grep.exe") $Exe -Force
    Write-Host "    ast-grep $Version kuruldu." -ForegroundColor DarkGray
} finally {
    Remove-Item $Tmp -Recurse -Force -ErrorAction SilentlyContinue
}
