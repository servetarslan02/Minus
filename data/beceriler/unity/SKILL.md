---
name: unity
description: "Unity Editor'ü MCP araçlarıyla yönetme: sahne, nesne, script, prefab, malzeme, animasyon, test, derleme."
metadata:
  version: "1.3"
---

# Unity (MCP for Unity)

Araçlar `unity` setinde (sahne, nesne, script, malzeme, animasyon, kamera, vfx, shader, paket, test, derleme...). Çok parametreli araçların tam tanımı `find_tool("<araç adı>")` ile okunur. Unity Editor açık ve MCP for Unity köprüsü çalışıyor olmalı; araç bağlantı hatası verirse kullanıcıdan projeyi Unity'de açmasını iste.

## Döngü
1. `manage_scene` / `find_gameobjects` ile durumu gör (değiştirmeden önce).
2. Küçük değişiklik: `manage_gameobject`, `manage_components`, `manage_material`, `manage_prefabs`.
3. Kod: `create_script` (yeni), `apply_text_edits` (var olan). Sonra `validate_script`, `refresh_unity`.
4. `read_console` ile hata/uyarı oku. Derleme hatası varsa düzelt, sonra devam.
5. Sahneyi kaydet (`manage_scene` save). Play denemesi: `manage_editor` ile play, `read_console`, stop.

## Derlemeyi kendin doğrula
- C# yazan hiçbir araç (`create_script`, `apply_text_edits`, `script_apply_edits`, `manage_script`, `.cs` için `write_file`/`edit_file`) derleme sonucunu bildirmez. Yazdıktan sonra `validate_script`, `refresh_unity`, sonra `read_console` ile `error CS` ara. Hata varsa iş bitmemiştir; yoksa Play denemesi yine ayrı kanıttır.
- Paket sınıfı ve namespace adlarını (`CinemachineVirtualCamera`, `PBMesh` eskidir) yazmadan önce `kod-kurallari` becerisine bak.
- `apply_text_edits` düzenlemesi `{startLine, startCol, endLine, endCol, newText}` alanlarıyla yazılır (1'den başlar).

## Kurallar
- Aracın parametreleri belirsizse önce bir kez `action` değerini deneyip hata mesajındaki geçerli değerleri oku; uydurma.
- Çok nesne gerekiyorsa tek tek, küçük adımlarla ilerle; her adımdan sonra `find_gameobjects` ile doğrula.
- Unity API'sinden emin değilsen `unity_reflect` (sınıf/üye arama) ya da `unity_docs` kullan.
- Oyun görüntüsü: `manage_camera` ile dosyaya al (`screenshot_file_name`), sonra `read_file` ile bak.
- Unity dışı pencere ya da açılır kutu için `desktop_control`, kütüphane dokümanı için `find_tool("library documentation")`. Unity içine masaüstü tıklaması girmez; Unity'de `unity` araçlarını kullan.
- Yeni Input System: proje "Input Manager" uyarısı verir; basit prototipte eski `Input` yeterli, kullanıcıya bildir.
- Test: `run_tests` (EditMode/PlayMode), sonucu konsoldan oku.
- Paket ekleme: `manage_packages`. Derleme: `manage_build` (uzun sürer).
- Script'leri `Assets/Scripts` altına koy, adı sınıf adıyla aynı olsun. Gri kutu (Cube/Capsule) prototip yap; varlık sonra.
- İşin sonunda: yapılanı, sahne durumunu ve açık kalan hataları 3-5 madde yaz.
