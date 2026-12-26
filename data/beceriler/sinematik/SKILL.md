---
name: sinematik
description: Oyun içi ara sahne (sinematik) - çekim listesi, ses/müzik/hareket üretimi, Unity Timeline + Cinemachine ile kurma, atlanabilirlik, doğrulama.
metadata:
  version: "1.0"
---

# Sinematik (Timeline + Cinemachine)

Ara sahneler oyunun kendi karakterleriyle Unity'de yapılır. Üretilmiş video (`uretim` `video`) yalnızca açılış ya da anı sahnesi gibi kısa, önceden çekilmiş parçalar içindir.

## 1. Çekim listesi (önce kullanıcı onayı)
`<proje>/Belgeler/Sinematik/<ad>.md` yaz. Her çekim için bir satır:
`| no | süre | kamera (tür, kime bakıyor) | kim ne yapıyor | replik | müzik/ses |`
Kamera türleri: geniş açılış, omuz üstü, yakın plan, yavaş yaklaşma (dolly). Bir çekim 2-6 sn. Listeyi kullanıcıya göster, onay almadan kurma.

## 2. Malzemeyi hazırla
- Replikler: `uretim` `seslendirme` (her karakter ayrı `--ad`, isterse `--ornek` ile sabit ses).
- Müzik: `uretim` `muzik`. Efekt sesleri: `varlik-bulma` ya da `uretim` `ses`.
- Hareketler: `animasyon` becerisi (hazır ya da `hareket` üretimi).
- Hepsini `Assets/Sinematik/<ad>/` altına al.

## 3. Unity'de kur
1. `manage_packages` ile `com.unity.timeline` kurulu mu bak, yoksa kur.
2. `manage_camera` `ensure_brain`; her çekim için `create_camera` (preset `static`/`dolly`/`follow`), `set_target`, `set_lens`. Adları `Cekim01`, `Cekim02`...
3. Timeline'ı `execute_code` ile kur. API'den emin değilsen önce `unity_reflect` ile doğrula; derlenmezse aynı kodu `Assets/Editor/` altında bir menü komutu olarak yaz.
```csharp
var tl = UnityEngine.ScriptableObject.CreateInstance<UnityEngine.Timeline.TimelineAsset>();
UnityEditor.AssetDatabase.CreateAsset(tl, "Assets/Sinematik/Acilis/Acilis.playable");
var pd = new UnityEngine.GameObject("Acilis_Yonetmen").AddComponent<UnityEngine.Playables.PlayableDirector>();
pd.playableAsset = tl; pd.playOnAwake = false;
var kam = tl.CreateTrack<Unity.Cinemachine.CinemachineTrack>(null, "Kamera");
pd.SetGenericBinding(kam, UnityEngine.Camera.main.GetComponent<Unity.Cinemachine.CinemachineBrain>());
var k1 = kam.CreateClip<Unity.Cinemachine.CinemachineShot>(); k1.start = 0; k1.duration = 4;
var shot = (Unity.Cinemachine.CinemachineShot)k1.asset;
shot.VirtualCamera.exposedName = UnityEditor.GUID.Generate().ToString();
pd.SetReferenceValue(shot.VirtualCamera.exposedName, UnityEngine.GameObject.Find("Cekim01").GetComponent<Unity.Cinemachine.CinemachineCamera>());
var ses = tl.CreateTrack<UnityEngine.Timeline.AudioTrack>(null, "Diyalog");
var r1 = ses.CreateClip(UnityEditor.AssetDatabase.LoadAssetAtPath<UnityEngine.AudioClip>("Assets/Sinematik/Acilis/koylu-01.wav")); r1.start = 1;
var anim = tl.CreateTrack<UnityEngine.Timeline.AnimationTrack>(null, "Koylu");
pd.SetGenericBinding(anim, UnityEngine.GameObject.Find("Koylu").GetComponent<UnityEngine.Animator>());
// FBX icinde gizli "__preview__" klibi de var; gercek klibi sec (System.Linq gerekir)
anim.CreateClip(UnityEditor.AssetDatabase.LoadAllAssetsAtPath("Assets/Animasyon/selam.fbx").OfType<UnityEngine.AnimationClip>().First(c => !c.name.StartsWith("__preview__")));
UnityEditor.AssetDatabase.SaveAssets();
```
4. Altyazı: TextMeshPro metni; replikleri `SignalTrack` ya da basit bir betikle zamanla.
5. Oyun bağlantısı: sahne başlayınca oyuncu kontrolü kapanır, `PlayableDirector.stopped` olunca açılır. Bir tuşla atlanabilir olmalı (`pd.time = pd.duration`).

## 4. Bitti demeden
1. `read_console` temiz.
2. Play, yönetmeni oynat; sonunda kontrolün oyuncuya döndüğünü ve atlamanın çalıştığını kontrol et.
3. Her çekimin ortasında (`pd.time` ayarla, `pd.Evaluate()`) `manage_camera` `screenshot` al; yolları çekim listesiyle birlikte kullanıcıya ver.
4. Zamanlama, kamera ve duygu kararını kullanıcı verir: "izleyip beğendin mi" diye sor, istediği çekimi düzelt.
