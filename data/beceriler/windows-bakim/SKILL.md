---
name: windows-bakim
description: Windows bakimi - gecici dosya temizligi, guncelleme, Defender taramasi, disk optimizasyonu, SFC/DISM.
metadata:
  version: "1.0"
---

# Windows bakimi

Her adimdan once kullaniciya ne yapacagini tek cumleyle soyle. Silme iceren adimlarda ONAY al. Yonetici gerektiren adimlari (isaretli: [ADMIN]) kullaniciya belirt; UAC'yi kullanici onaylar.

## 1. Durum tespiti (onaysiz, sadece okuma)
```powershell
Get-Volume -DriveLetter C | Select-Object @{n='BosGB';e={[math]::Round($_.SizeRemaining/1GB,1)}}
"Temp: {0:N2} GB" -f ((Get-ChildItem $env:TEMP -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum/1GB)
winget upgrade --include-unknown --accept-source-agreements
Get-MpComputerStatus | Select-Object AMServiceEnabled,RealTimeProtectionEnabled,AntivirusSignatureLastUpdated,FullScanEndTime,QuickScanEndTime
```
Sonuclari ozetle ve hangi adimlari onerdigini sor.

## 2. Gecici dosyalar (onayla)
- Kullanici temp: `Get-ChildItem $env:TEMP -Force | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue` (kilitli dosyalar atlanir, normaldir).
- Kac GB bosaldigini once/sonra olcerek bildir.
- Geri Donusum Kutusu'nu BOSALTMA; bunu kullaniciya birak.

## 3. Uygulama guncellemeleri (onayla)
- `uygulama-yonetimi` becerisindeki guncelleme adimlarini uygula.

## 4. Defender (onaysiz baslatilabilir)
- Imza guncelle: `Update-MpSignature`
- Hizli tarama: `Start-MpScan -ScanType QuickScan` (uzun surer; `run_background_job` kullan).

## 5. Disk optimizasyonu [ADMIN]
- SSD icin TRIM: `Optimize-Volume -DriveLetter C -ReTrim -Verbose`

## 6. Sistem dosyasi onarimi [ADMIN] (yalnizca sorun varsa)
- `DISM /Online /Cleanup-Image /RestoreHealth` sonra `sfc /scannow` (her biri 10-30 dk; arka planda calistir).

## Bitis
Yapilanlari, kazanilan alani ve kalan onerileri 3-6 maddede ozetle. Yeniden baslatma gerekiyorsa soyle.
