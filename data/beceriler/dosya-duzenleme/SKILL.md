---
name: dosya-duzenleme
description: Klasör düzenleme (İndirilenler, masaüstü), dosyaları türüne göre sınıflandırma, yinelenen/kopya ve büyük dosya bulma, toplu yeniden adlandırma.
metadata:
  version: "1.1"
---

# Dosya duzenleme

## Altin kural: once plan, sonra uygulama
1. Hedef klasoru oku (`Get-ChildItem -File -Recurse:$false`), dosya sayisini ve toplam boyutu cikar.
2. Ne yapacagini **tablo halinde** goster (kaynak -> hedef). Ilk 20 satiri goster, kalaninin sayisini yaz.
3. Plani uygula; yalnizca istenen klasore dokun, sonunda ne tasindigini raporla.

## Ture gore klasorleme (varsayilan kategoriler)
| Klasor | Uzantilar |
|---|---|
| Belgeler | .pdf .doc .docx .xls .xlsx .ppt .pptx .txt .md .odt .csv |
| Resimler | .jpg .jpeg .png .gif .webp .bmp .heic .svg |
| Videolar | .mp4 .mkv .avi .mov .webm |
| Muzik | .mp3 .wav .flac .m4a .ogg |
| Arsivler | .zip .rar .7z .tar .gz |
| Kurulumlar | .exe .msi .msix |
| Diger | geri kalan |

Tasima: `Move-Item -LiteralPath <kaynak> -Destination <hedef>`; ayni ad varsa ` (2)` ekle, ustune yazma.

## Buyuk dosyalar
```powershell
Get-ChildItem <klasor> -Recurse -File -ErrorAction SilentlyContinue | Sort-Object Length -Descending | Select-Object -First 25 FullName,@{n='MB';e={[math]::Round($_.Length/1MB)}},LastWriteTime
```

## Yinelenenler
Once boyuta gore grupla, sadece ayni boyuttakilerin `Get-FileHash -Algorithm SHA256` degerine bak. Silmeyi oner ama hangisinin kalacagini kullanici secsin.

## Silme
Kalici silme YOK. Geri Donusum Kutusu'na gonder:
```powershell
$p = '<tam yol>'
if (-not (Test-Path -LiteralPath $p)) { throw "Dosya bulunamadi: $p" }
Add-Type -AssemblyName Microsoft.VisualBasic
[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p,'OnlyErrorDialogs','SendToRecycleBin')
```
Not: PowerShell'de yerlesik `Move-ToRecycleBin` cmdlet'i olmadigi icin senkron ve guvenli olan `VisualBasic.FileIO` kullanilir; klasorler icin `DeleteDirectory` kullan.

## Bitis
Kac dosya tasindi / ne kadar alan acildi, yeni klasor yapisini kisaca goster.
