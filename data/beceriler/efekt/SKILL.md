---
name: efekt
description: Görsel efekt (VFX) ve oyun hissi - parçacık efektleri, kıvılcım, kılıç izi, büyü, vuruş paketi (efekt + ses + kamera sarsıntısı + duraklama), doğrulama.
metadata:
  version: "1.1"
---

# Efekt (VFX) ve oyun hissi

## Malzeme
- Parçacık dokuları: `varlik-bulma` ile Kenney "Particle Pack" (CC0). Özel doku gerekirse `uretim` `gorsel`: "single glowing magic spark, centered, pure black background" (siyah zemin, eklemeli/additive malzemeyle kullanılır; `--seffaf` verme).
- Malzeme: URP `Universal Render Pipeline/Particles/Unlit`, Surface Type Transparent, Blending Additive (ışık, ateş, büyü) ya da Alpha (duman, toz). `manage_material` ile kur.

## Efekti kur
- `manage_vfx` `particle_*` ile ParticleSystem; eylem ve özellik adlarını bilmiyorsan `find_tool("manage_vfx")`. VFX Graph yerine ParticleSystem kullan (daha basit, URP'de sorunsuz).
- Kılıç/hızlı hareket izi: `trail_*` ile TrailRenderer (genişlik eğrisi uca doğru incelir, ömür 0,1-0,2 sn).
- Her efekt kısa ömürlü bir prefab: `Assets/Efektler/<Ad>.prefab`, Looping kapalı, Stop Action = Destroy, efekt başına en fazla ~200 parçacık.
- Tipik ayarlar: vuruş kıvılcımı (patlama 15-30 parçacık, ömür 0,2-0,4 sn, hız 4-8, küçülerek söner); büyü (dönen halka + parlayan çekirdek + ışık); toz (yavaş, büyüyen, alfası azalan).

## Vuruş paketi (oyun hissi)
Vuruş anında (animasyon olayı `VurusAni`) hepsi birlikte:
1. Efekt prefabını temas noktasında oluştur.
2. Ses (`AudioSource.PlayOneShot`, perde ±%10 rastgele).
3. Kamera sarsıntısı: kamerada `manage_camera` `add_extension` `CinemachineImpulseListener`, silahta `CinemachineImpulseSource`, vuruşta `GenerateImpulse()`.
4. Kısa duraklama (hit-stop): `Time.timeScale = 0.05f`, 0,05-0,08 sn gerçek zamanla bekle, geri 1.
5. Vurulan nesnede kısa beyaz yanıp sönme ya da geri itilme.

## Bitti demeden
1. `read_console` temiz.
2. Play'de efekti tetikle; `find_gameobjects` ile oluştuğunu ve sonra yok olduğunu gör.
3. Görüntü: efekti tetikleyip hemen `manage_camera` `screenshot` al (gerekirse `execute_code` ile `ParticleSystem.Simulate(0.15f)`), yolu kullanıcıya ver.
4. Efektin güzel ve yerinde olup olmadığını kullanıcı söyler; renk, boyut, süre için onun tarifine göre düzelt.
