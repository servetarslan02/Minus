---
name: test-dongusu
description: "Yaptığın işin çalıştığını Unity'de doğrulama: konsol, play denemesi, test, görsel kontrol."
metadata:
  version: "1.1"
---

# Doğrulama döngüsü

"Bitti" demeden önce şu sırayı uygula; her adımın sonucunu raporda 1 satırla yaz.
1. `read_console`: hata yok mu? (Input Manager uyarısı bilinen, geçilir.) Script yazan araç cevabındaki `DERLEME HATASI` / `Kopru derledi: hata yok` satırı derlemenin kanıtıdır; `DERLEME HATASI` varken sonraki adıma geçme.
2. `find_gameobjects` / `manage_components`: istenen nesne ve bileşenler gerçekten sahnede mi?
3. Play denemesi: `manage_editor` ile Play, birkaç saniye sonra `read_console`, sonra Stop. Çalışma zamanı hatası (NullReference vb.) varsa düzelt.
   Oyuncu girdisini (tıklama, tuş) taklit edemezsin: ekran tıklaması ya da sahte tuş Unity'nin Input System'ine ulaşmaz, bunu deneme. Bunun yerine girdinin tetiklediği metodu `public` yap (`Savur()`, `Zipla()`), Play'deyken `execute_code` ile çağır, sonucu konsoldan ya da nesnenin durumundan (can, konum) oku. Metodu atlayıp sonucu doğrudan yapmak (hasarı elle `Damage` ile vermek) test sayılmaz: test ettiğin kod, oyunun çalıştıracağı kodun kendisi olmalı.
   Örnek (Play'de): `Object.FindFirstObjectByType<OyuncuHareket>().Savur();` ardından hedefin canını `Debug.Log` ile yaz, önceki değerle karşılaştır.
   Gerçek girdiyle oynanış (his, zorluk) kullanıcının testidir; ondan Play'de denemesini iste.
4. Test projede varsa `run_tests`; sonucu konsoldan oku.
5. Görsel kontrol gerekiyorsa `manage_camera` ile görüntü al ya da kullanıcıdan ekrana bakmasını iste; görünüm yargısını (güzel mi?) ona bırak.
6. Hepsi temizse `surum-kontrol` ile commit.

Sahne kaydedilmemişse `manage_scene` ile `Assets/Scenes/<Ad>.unity` olarak kaydet (adı ve yolu ver).
