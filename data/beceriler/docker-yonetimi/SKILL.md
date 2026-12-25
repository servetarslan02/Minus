---
name: docker-yonetimi
description: Docker konteynerleri, Compose yiginlari, log inceleme, saglik kontrolu ve imaj/volume bakimi.
metadata:
  version: "1.0"
---

# Docker ve Compose Yonetimi

## 1. Once Oku, Sonra Islem Yap
- `docker` MCP sunucusuyla once konteyner durumunu, Compose servislerini, saglik kontrolunu ve son loglari incele.
- Docker Desktop kapaliysa kullaniciya Docker Desktop'i baslatmasini bildir (MCP istemcisini yeniden baslatmaya gerek yok).

## 2. Guvenli Islem Kurallari
- `docker system prune -a`, `--volumes` silme veya veritabani volume'unu kaldiran komutlari kullanici onayi olmadan calistirma.
- Hata ayiklarken tum logu degil son 50-100 satiri veya hata zamani civarini cek.
- Compose degisikliklerinden sonra servislerin `healthy` / `running` durumuna gectigini ve portlarin dinledigini dogrula.
