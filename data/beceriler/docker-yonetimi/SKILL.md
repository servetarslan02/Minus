---
name: docker-yonetimi
description: Docker konteynerleri, Compose yığınları, log inceleme, çökme ve sağlık kontrolü, imaj/volume bakımı.
metadata:
  version: "1.1"
---

# Docker ve Compose Yonetimi

## 1. Once Oku, Sonra Islem Yap
- Once konteyner durumunu, Compose servislerini, saglik kontrolunu ve son loglari incele: `docker` MCP sunucusu bagliysa onunla, degilse `powershell` ile (`docker ps -a`, `docker compose ps`, `docker inspect <ad>`, `docker logs --tail 100 <ad>`).
- Docker Desktop kapaliysa kullaniciya Docker Desktop'i baslatmasini bildir (MCP istemcisini yeniden baslatmaya gerek yok).

## 2. Guvenli Islem Kurallari
- `docker system prune -a`, `--volumes` silme veya veritabani volume'unu kaldiran komutlari kullanici onayi olmadan calistirma.
- Hata ayiklarken tum logu degil son 50-100 satiri veya hata zamani civarini cek.
- Compose degisikliklerinden sonra servislerin `healthy` / `running` durumuna gectigini ve portlarin dinledigini dogrula.
