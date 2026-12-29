---
name: sistem-durumu
description: Saglik ve performans raporu ("PC nasil", "neden yavas") - CPU, RAM, GPU, disk, pil, son hatalar.
context: fork
allowed-tools: powershell
metadata:
  version: "1.1"
---

# Sistem durumu raporu

Yalnizca OKUMA yap; hicbir ayari degistirme. Asagidaki PowerShell komutlarini sirayla calistir (her biri ayri `powershell` cagrisi, timeout 120), sonuclari yorumla.

1. Donanim ve yuk:
   ```powershell
   Get-CimInstance Win32_Processor | Select-Object Name,LoadPercentage
   $os=Get-CimInstance Win32_OperatingSystem; "RAM: {0:N1} GB bos / {1:N1} GB" -f ($os.FreePhysicalMemory/1MB),($os.TotalVisibleMemorySize/1MB)
   nvidia-smi --query-gpu=name,temperature.gpu,utilization.gpu,memory.used,memory.total --format=csv
   ```
2. En cok kaynak kullananlar:
   ```powershell
   Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 10 Name,@{n='RAM_MB';e={[int]($_.WorkingSet64/1MB)}},CPU
   ```
3. Diskler ve saglik:
   ```powershell
   Get-Volume | Where-Object DriveLetter | Select-Object DriveLetter,FileSystemLabel,@{n='BosGB';e={[math]::Round($_.SizeRemaining/1GB,1)}},@{n='ToplamGB';e={[math]::Round($_.Size/1GB,1)}}
   Get-PhysicalDisk | Select-Object FriendlyName,MediaType,HealthStatus,OperationalStatus
   ```
4. Pil (dizustu):
   ```powershell
   Get-CimInstance Win32_Battery | Select-Object EstimatedChargeRemaining,BatteryStatus
   ```
5. Acilista calisanlar:
   ```powershell
   Get-CimInstance Win32_StartupCommand | Select-Object Name,Location
   ```
6. Son 24 saatteki kritik/hata olaylari (ilk 15):
   ```powershell
   Get-WinEvent -FilterHashtable @{LogName='System'; Level=1,2; StartTime=(Get-Date).AddDays(-1)} -MaxEvents 15 -ErrorAction SilentlyContinue | Select-Object TimeCreated,ProviderName,Id,@{n='Mesaj';e={$_.Message.Split("`n")[0]}}
   ```

## Rapor bicimi (Turkce)
- **Ozet**: tek cumle genel durum (iyi / dikkat / sorun).
- **Bulgular**: madde madde; her maddede olcum + ne anlama geldigi.
- **Oneriler**: en fazla 5 madde, en etkili olan basta. Degisiklik gerektirenleri "onayinla yapabilirim" diye belirt.
- Esikler: RAM bos < %10, disk bos < %15, GPU > 85 C, pil saglik/sarj sorunlari, tekrar eden kritik olaylar -> "dikkat".
