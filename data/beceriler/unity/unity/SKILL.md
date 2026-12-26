---
name: unity
description: Unity Editor'ü MCP araçlarıyla yönetme: sahne, nesne, script, prefab, malzeme, animasyon, test, derleme.
metadata:
  version: "1.2"
---

# Unity (MCP for Unity)

Araçlar `unity` setinde (sahne, nesne, script, malzeme, animasyon, kamera, vfx, shader, paket, test, derleme...). Çok parametreli araçların tam tanımı `arac_yardim(arac)` ile okunur. Unity Editor açık olmalı; kapalıysa araç hatası `unity_ac.ps1` komutunu söyler.

## Döngü
1. `manage_scene` / `find_gameobjects` ile durumu gör (değiştirmeden önce).
2. Küçük değişiklik: `manage_gameobject`, `manage_components`, `manage_material`, `manage_prefabs`.
3. Kod: `create_script` (yeni), `apply_text_edits` (var olan). Sonra `validate_script`, `refresh_unity`.
4. `read_console` ile hata/uyarı oku. Derleme hatası varsa düzelt, sonra devam.
5. Sahneyi kaydet (`manage_scene` save). Play denemesi: `manage_editor` ile play, `read_console`, stop.

## Otomatik denetim (köprü ve dosya araçları)
- C# yazan her yol denetlenir: `create_script`, `apply_text_edits`, `script_apply_edits`, `manage_script` ve proje içindeki `.cs` için `write_file`/`edit_file`.
- Olmayan `using` namespace'i ya da eskimiş sınıf (`CinemachineVirtualCamera`, `PBMesh`...) varsa kod gönderilmez; cevap `KOD GONDERILMEDI` ile doğru adı söyler. O adı kullanıp tekrar gönder.
- Yazılan script Unity'de derlenir, derleme bitene kadar beklenir. Cevapta `DERLEME HATASI` varsa iş bitmemiştir; `Kopru derledi: ... hata yok` görürsen derleme temizdir. Yine de Play denemesi ayrı kanıttır.
- `apply_text_edits` düzenlemesi `{startLine, startCol, endLine, endCol, newText}` alanlarıyla yazılır (1'den başlar).
- `.asmdef` dosyası yazınca JSON denetlenir.

## Kurallar
- Aracın parametreleri belirsizse önce bir kez `action` değerini deneyip hata mesajındaki geçerli değerleri oku; uydurma.
- Çok nesne gerekiyorsa tek tek, küçük adımlarla ilerle; her adımdan sonra `find_gameobjects` ile doğrula.
- Unity API'sinden emin değilsen `unity_reflect` (sınıf/üye arama) ya da `unity_docs` kullan.
- Kısa tanımlı araçlar (açıklamasında "arac_yardim ile parametreleri oku" yazanlar): önce `arac_yardim(arac)`, sonra çağır.
- Oyun görüntüsü: `manage_camera` ile dosyaya al (`screenshot_file_name`), sonra `read_file` ile bak.
- Bekleyen araçlar (listede görünmez, gerekince yükle): masaüstü (Unity dışı pencere, açılır kutu: `search_tool("click")`/`("screenshot")`) ve kütüphane dokümanı (`search_tool("docs")`). Bulunanı `add_tool` ile ekle. Unity içine masaüstü tıklaması girmez; Unity'de `unity` araçlarını kullan.
- Yeni Input System: proje "Input Manager" uyarısı verir; basit prototipte eski `Input` yeterli, kullanıcıya bildir.
- Test: `run_tests` (EditMode/PlayMode), sonucu konsoldan oku.
- Paket ekleme: `manage_packages`. Derleme: `manage_build` (önce kullanıcıya sor, uzun sürer).
- Script'leri `Assets/Scripts` altına koy, adı sınıf adıyla aynı olsun. Gri kutu (Cube/Capsule) prototip yap; varlık sonra.
- İşin sonunda: yapılanı, sahne durumunu ve açık kalan hataları 3-5 madde yaz.
