---
name: guvenlik-kontrolu
description: "Bilgisayarın güvenlik denetimi: virüs ve Defender durumu, güvenlik duvarı, Windows Update, açılış öğeleri, şüpheli süreç ve programlar, açık portlar."
metadata:
  version: "1.2"
---

# Guvenlik denetimi (sadece okuma)

Hicbir ayari degistirme; yalnizca raporla ve oner.

1. Defender:
   ```powershell
   Get-MpComputerStatus | Select-Object AntivirusEnabled,RealTimeProtectionEnabled,AntivirusSignatureLastUpdated,QuickScanEndTime,FullScanEndTime
   Get-MpThreatDetection | Select-Object -First 10 InitialDetectionTime,ThreatID,ActionSuccess
   ```
2. Guvenlik duvari: `Get-NetFirewallProfile | Select-Object Name,Enabled`
3. Bekleyen guncellemeler (yavas olabilir; uzarsa kendiliginden arka plan isine doner):
   ```powershell
   try {
     $s = New-Object -ComObject Microsoft.Update.Session
     $r = $s.CreateUpdateSearcher().Search('IsInstalled=0 and IsHidden=0')
     $r.Updates | Select-Object Title
   } catch { "Windows Update sorgusu atlandi: $($_.Exception.Message)" }
   ```
4. Acilis ogeleri ve zamanlanmis gorevler (Microsoft disi):
   ```powershell
   Get-CimInstance Win32_StartupCommand | Select-Object Name,Command,Location
   Get-ScheduledTask | Where-Object { $_.TaskPath -notlike '\Microsoft\*' -and $_.State -ne 'Disabled' } | Select-Object TaskName,TaskPath,State
   ```
5. Imzasiz calisan surecler (benzersiz exe yolu basina bir kez, ilk 20):
   ```powershell
   Get-Process | Where-Object Path | Select-Object -Unique Name,Path | ForEach-Object {
     $s = Get-AuthenticodeSignature -LiteralPath $_.Path -ErrorAction SilentlyContinue
     if ($s -and $s.Status -ne 'Valid') { [pscustomobject]@{Ad=$_.Name;Yol=$_.Path;Imza=$s.Status} }
   } | Select-Object -First 20
   ```
6. Dinleyen portlar: `Get-NetTCPConnection -State Listen | Select-Object LocalAddress,LocalPort,OwningProcess -First 30`

## Rapor
- Genel not (iyi / dikkat / risk).
- Her riskli bulgu: ne oldugu, neden onemli, onerilen adim.
- Bilinen kullanici araclari (Docker, WARP, Chrome Remote Desktop, Git, Node, Python, NVIDIA, MSI, SteelSeries, Logitech) normaldir; bunlari risk diye isaretleme.
