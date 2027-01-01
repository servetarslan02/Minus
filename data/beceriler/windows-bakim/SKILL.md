---
name: windows-bakim
description: "Windows bakımı ve temizliği: geçici dosyalar, yer açma, güncelleme, Defender taraması, disk optimizasyonu, SFC/DISM."
metadata:
  version: "1.1"
---

# Windows bakimi

Her adimdan once kullaniciya ne yapacagini tek cumleyle soyle. Yonetici gerektiren adimlari (isaretli: [ADMIN]) kullaniciya belirt; UAC'yi kullanici onaylar.

## 1. Durum tespiti (sadece okuma)
```powershell
Get-Volume -DriveLetter C | Select-Object @{n='BosGB';e={[math]::Round($_.SizeRemaining/1GB,1)}}
"Temp: {0:N2} GB" -f ((Get-ChildItem $env:TEMP -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum/1GB)
winget upgrade --include-unknown --accept-source-agreements
Get-MpComputerStatus | Select-Object AMServiceEnabled,RealTimeProtectionEnabled,AntivirusSignatureLastUpdated,FullScanEndTime,QuickScanEndTime
```
Sonuclari ozetle ve istenen bakimin adimlarina gec.

## 2. Gecici dosyalar
- Kullanici temp, yalnizca 2 gundur dokunulmayanlar (calisan programlarin ve kurulumlarin dosyalari kalsin): `$s=(Get-Date).AddDays(-2); Get-ChildItem $env:TEMP -Recurse -File -Force -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -lt $s -and $_.CreationTime -lt $s } | Remove-Item -Force -ErrorAction SilentlyContinue` (kilitli dosyalar atlanir, normaldir).
- Kac GB bosaldigini once/sonra olcerek bildir.
- Geri Donusum Kutusu'nu BOSALTMA; bunu kullaniciya birak.

## 3. Uygulama guncellemeleri
- `uygulama-yonetimi` becerisindeki guncelleme adimlarini uygula.

## 4. Defender
- Imza guncelle: `Update-MpSignature`
- Hizli tarama: `Start-MpScan -ScanType QuickScan` (uzun surer; `run_background_job` kullan).

## 5. Disk optimizasyonu [ADMIN]
- SSD icin TRIM: `Optimize-Volume -DriveLetter C -ReTrim -Verbose`

## 6. Sistem dosyasi onarimi [ADMIN] (yalnizca sorun varsa)
- `DISM /Online /Cleanup-Image /RestoreHealth` sonra `sfc /scannow` (her biri 10-30 dk; arka planda calistir).

## Bitis
Yapilanlari, kazanilan alani ve kalan onerileri 3-6 maddede ozetle. Yeniden baslatma gerekiyorsa soyle.
