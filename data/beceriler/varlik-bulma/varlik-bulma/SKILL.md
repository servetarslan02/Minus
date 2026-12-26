---
name: varlik-bulma
description: Oyun için telifsiz 3B model, karakter, animasyon, doku, HDRI, ses ve müzik bulma ve indirme (Poly Haven, ambientCG, Freesound, Sketchfab, OpenGameArt, itch.io, Kenney).
metadata:
  version: "1.0"
---

# Varlık bulma (oyun)

Komut (shell). Hedef her zaman `C:/Users/serve/Jarvis/OyunStudyo/varliklar/<tür>`:
```
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py ara polyhaven "crate" --tur models
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py indir polyhaven wooden_crate_01 C:/Users/serve/Jarvis/OyunStudyo/varliklar/modeller
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py ara ambientcg "brick"
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py indir ambientcg Bricks051 C:/Users/serve/Jarvis/OyunStudyo/varliklar/dokular
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py ara freesound "sword hit"
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py indir freesound 12345 C:/Users/serve/Jarvis/OyunStudyo/varliklar/sesler
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py ara sketchfab "low poly tree"
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py ara opengameart "battle" --tur muzik
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py indir opengameart battle-theme-a C:/Users/serve/Jarvis/OyunStudyo/varliklar/muzik
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py ara itch "rigged character"
python C:/Users/serve/Jarvis/beceriler/studyo/varlik-bulma/varlik.py indir itch quaternius/universal-animation-library C:/Users/serve/Jarvis/OyunStudyo/varliklar/animasyon
```

## Hangi kaynak
- 3B prop/ortam: Poly Haven (`--tur models`, CC0, FBX iner; Unity FBX'i doğal okur), Sketchfab (yalnızca CC0/CC-BY gösterilir ve iner, token ister).
- Yüzey dokusu: ambientCG (`indir ... --cozunurluk 1K-JPG`), Poly Haven `--tur textures`.
- Gökyüzü/ışık: Poly Haven `--tur hdris`.
- Ses/efekt: Freesound (`FREESOUND_KEY`). Ticari olmayan lisanslı sesi script reddeder.
- Müzik: OpenGameArt (`--tur muzik`; `ses`, `2d`, `3d`, `doku` de var). Anahtarsız; yalnızca CC0, CC-BY, OGA-BY iner (GPL ve ShareAlike reddedilir). Zip paketler açılır. Döngü müzik için adda "loop" ara.
- Fotoğraf/video: `gorsel-bulma` (Pixabay).
- Unity Asset Store: yalnızca yukarıdaki kaynaklarda olmayan hazır araç/sistem (diyalog, shader vb.) gerekirse. Paketi hesaba eklemek ("Add to My Assets") sözleşme kabulüdür ve kullanıcının işidir: ücretsiz aday paketleri bağlantı ve lisansıyla listele, kullanıcıdan eklemesini iste. Eklenince Package Manager > My Assets'ten indir, projeye aktar, `KAYNAKLAR.md`ye yaz. Asset Store sitesine bot/kazıma ile girme.
- Karakter/animasyon: itch.io (`ara itch "rigged character"`, `indir itch quaternius/universal-animation-library ...`). Hesapsız; yalnızca sayfadaki "Asset license" CC0/CC-BY ise ve ücretsiz dosya varsa iner (ücretli sürümler atlanır). İyi kaynaklar: `quaternius/universal-animation-library` (insansı animasyonlar, Unity Humanoid; `-2` ücretli), `quaternius/universal-base-characters`, `kaylousberg/kaykit-adventurers`, `kaylousberg/kaykit-character-animations`. Kenney paketleri itch'te değil kendi sitesinden: `ara kenney "character"`, `indir kenney mini-characters ...` (CC0, hesapsız). Godot'ya özel paketleri seçme. Mixamo Adobe hesabı ister: yalnızca kullanıcı isterse.

## Kurallar
- Arama terimi İngilizce ve kısa. Karar vermeden önce en az 3 aday gör, düşük poligonlu olanı seç.
- Her indirme hedef klasöre `KAYNAKLAR.md` yazar (kaynak, lisans); silme. CC-BY varlık oyunun krediler bölümüne yazılmalı, kullanıcıya hatırlat.
- Önce `varliklar` altına indir, sonra Unity projesinde `Assets/...` altına kopyala ve `refresh_unity` yap. Poly Haven modelinde `textures` alt klasörünü FBX yanında tut.
- Anahtar yoksa (`HATA: ... tanimli degil`) kullanıcıya söyle; uydurma, başka servise geçme.
- Boyut: 1k çözünürlükle başla; ancak gerekirse 2k.
- Hayran yapımı (fan art) veya bilinen oyun/film/anime karakteri modeli alma (ör. NieR, League of Legends, Silksong): lisans CC-BY yazsa da karakterin hakkı başkasındadır.
- CC-BY varlıkta yazar, sayfadaki "Attribution Instructions" farklı birini gösteriyorsa onu `KAYNAKLAR.md` satırına ekle.
