---
name: animasyon
description: Karakter animasyonu - üretilen karaktere iskelet, hazır hareket bulma veya üretme, Unity'ye Humanoid olarak alma, Animator, vuruş anı olayları, dudak senkronu, doğrulama.
metadata:
  version: "1.3"
---

# Animasyon

## 0. Karakterin iskeleti yoksa
`uretim` ile üretilen (model3d) ya da iskeletsiz indirilen karakter hareket edemez. Önce iskelet ekle:
```
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py iskelet C:/Users/serve/Jarvis/OyunStudyo/varliklar/modeller/goblin.glb --ad goblin --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/modeller
```
- Çıktı `goblin-iskeletli.fbx` (Unity için), `.glb` ve `goblin-iskeletli-doku.png`. İnsansı karakterde kemikler VRoid adlı (`J_Bip_C_Hips`...), Humanoid otomatik eşlenir. Hayvan/canavar/nesne için `--genel` (Generic kalır, insan hareketleri uymaz).
- İyi sonuç için kaynak görsel T-pozunda, kollar yana açık, tek karakter, düz arka plan olsun (`gorsel` tarifine "T-pose, arms spread, full body, front view" ekle).
- Kaggle işi iskeleti kendisi düzeltir (gövde kemiklerini gövdenin içine alır, pelerin/kuyruk gibi ek kemikleri en yakın gövde kemiğine bağlar) ve **bükme testi** yapar: çıktıda `bukme testi goblin {... "uzun3x": 0.06}` satırı olur. `uzun3x` 0,5'ten büyükse `UYARI` da yazar: ağırlıklar bozuk, animasyonda deri uzar. O zaman bir kez daha üret; yine olmazsa kullanıcıya söyle.
- Unity'ye alırken (2. bölümdeki gibi Humanoid) doku FBX'ten gelmez, karakter beyaz görünür. `-doku.png`'yi modelin yanına kopyala, URP Lit materyal yap (`_BaseMap` = doku), FBX'e bağla:
```csharp
var mat = new UnityEngine.Material(UnityEngine.Shader.Find("Universal Render Pipeline/Lit"));
mat.SetTexture("_BaseMap", UnityEditor.AssetDatabase.LoadAssetAtPath<UnityEngine.Texture2D>("Assets/Modeller/goblin-iskeletli-doku.png"));
UnityEditor.AssetDatabase.CreateAsset(mat, "Assets/Modeller/goblin.mat");
var imp = (UnityEditor.ModelImporter)UnityEditor.AssetImporter.GetAtPath("Assets/Modeller/goblin-iskeletli.fbx");
foreach (var m in UnityEditor.AssetDatabase.LoadAllAssetsAtPath(imp.assetPath)) if (m is UnityEngine.Material)
    imp.AddRemap(new UnityEditor.AssetImporter.SourceAssetIdentifier(typeof(UnityEngine.Material), m.name), mat);
imp.SaveAndReimport();
```
- Unity'de Humanoid yaparken "Avatar is not valid" çıkarsa kullanıcıya söyle; iskelet tutmadı demektir (Mixamo otomatik iskelet ya da tekrar üret).
- **İskeletli karakteri gözünle kontrol et (atlama):** 6. bölümdeki "kare resmi" kodunu T-poz ve bir hareketle çalıştır, PNG'yi `read_file` ile aç. Deri uzamış, sivri çıkıntı, kopmuş uzuv, beyaz (dokusuz) görünüm varsa bitmedi.

## 1. Hareketi bul ya da üret (sırayla dene)
1. Hazır: `varlik-bulma` ile `itch quaternius/universal-animation-library` (yüzlerce insansı hareket, CC0) veya KayKit paketleri.
2. Mixamo: hesap ister; kullanıcıdan istenen hareketleri "FBX, Without Skin" indirip `varliklar/animasyon`'a koymasını iste.
3. Üret: `uretim` becerisi, `hareket` türü (`--adet 2` ile iki deneme). Çıktı insansı iskeletli FBX'tir.
   - Tarifi ayakta başlat: "a person stands upright, then ..." (HY-Motion "collapses" gibi tariflerde klibi yerde başlatabiliyor). İş her klibin ilk karesini ölçer, ayakta değilse başka tohumla dener; yine olmazsa çıktıda `UYARI ... ilk karede ayakta degil` yazar: o klibi kullanma, tarifi değiştirip yeniden üret. Yerde/oturarak başlaması gereken klipte `--yerden` ver.
Basit nesne hareketi (kapı, sandık, platform, arayüz) için dosya arama: `manage_animation` `clip_*` ile anahtar kare kur ya da kodla yap.

## 2. Unity'ye al
`import_model_file` ile `Assets/Animasyon/` altına kopyala. Sonra Humanoid yap (`execute_code`):
```csharp
var imp = (UnityEditor.ModelImporter)UnityEditor.AssetImporter.GetAtPath("Assets/Animasyon/kilic-savurma-1.fbx");
imp.animationType = UnityEditor.ModelImporterAnimationType.Human;
imp.avatarSetup = UnityEditor.ModelImporterAvatarSetup.CreateFromThisModel;
imp.SaveAndReimport();
var c = imp.defaultClipAnimations;
foreach (var k in c) { k.loopTime = false; k.lockRootRotation = true; k.keepOriginalOrientation = true; }
imp.clipAnimations = c; imp.SaveAndReimport();
```
- Yürüme/koşma/bekleme döngüleri için `loopTime = true`.
- Karakter modeli de Humanoid olmalı; Humanoid'den Humanoid'e hareket otomatik aktarılır. Biri Generic kalırsa hareket bozuk görünür.
- `read_console` ile "Avatar is not valid" gibi uyarı var mı bak.

## 3. Animator
- `manage_animation` `controller_*` ile `Assets/Animasyon/<Karakter>.controller` oluştur; parametreler (`Hiz` float, `Saldir` trigger, `Vuruldu` trigger, `Oldu` bool), durumlar ve geçişler ekle. Eylemi bilmiyorsan `arac_yardim("manage_animation")`.
- Bekleme/yürüme/koşma için `Hiz`'a bağlı 1D blend tree; araç desteklemezse `execute_code` içinde `AnimatorController.CreateBlendTreeInController` kullan.
- Saldırı gibi tek seferlik geçişlerde Has Exit Time kapalı, geçiş süresi 0,05-0,15 sn.
- Kod tarafı: `Animator.SetFloat/SetTrigger`; parametre adlarını sabit (`Animator.StringToHash`) tut.
- Karakteri NavMeshAgent ya da kod yürütüyorsa Animator'da `applyRootMotion = false`; yoksa klip karakteri yerinden kaydırır.
- Ölüm durumundan çıkış geçişi koyma; ölüm klibi `loopTime = false`, son karede kalır. Karakteri kapatan kod (SetActive(false)) ölüm klibi bitmeden çalışırsa hareket görünmez: kapatmayı klip süresi kadar geciktir.
- Kapsül yer tutucuyu modelle değiştirirken AI/collider/ses bileşenlerini taşı: modeli kapsülün çocuğu yap (yerel konum 0, ayaklar zeminde), kapsülün MeshRenderer'ını kapat; Animator modelde, betik `GetComponentInChildren<Animator>()` ile bulur.

## 4. Vuruş anı (oyun hissi)
Hasarı, sesi ve efekti hareketin tam vuruş karesinde tetikle. Klibe olay ekle (zaman 0-1 arası, normalleştirilmiş):
```csharp
var imp = (UnityEditor.ModelImporter)UnityEditor.AssetImporter.GetAtPath("Assets/Animasyon/kilic-savurma-1.fbx");
var c = imp.clipAnimations.Length > 0 ? imp.clipAnimations : imp.defaultClipAnimations;
c[0].events = new[] { new UnityEngine.AnimationEvent { time = 0.45f, functionName = "VurusAni" } };
imp.clipAnimations = c; imp.SaveAndReimport();
```
Karakterdeki bir betikte `public void VurusAni()` hasar + `efekt` becerisindeki vuruş paketi (efekt, ses, kamera sarsıntısı, kısa duraklama).

## 5. Dudak senkronu (konuşan karakter)
Paket bir kez: `manage_packages` ile `https://github.com/hecomi/uLipSync.git#upm` (MIT; önce `com.unity.burst` ve `com.unity.mathematics`). KAYNAKLAR.md'ye yaz.
Önce karakterin ağız şekli (blendshape) var mı bak: `SkinnedMeshRenderer.sharedMesh.blendShapeCount` ve adları. VRoid/VRM karakterde `Fcl_MTH_A/I/U/E/O`, bazı modellerde `jawOpen`, `mouth...` olur. Üretilen (model3d) ve çoğu low-poly karakterde yoktur.

**A) Ağız şekli varsa** (`execute_code`, adları karaktere göre değiştir; `System.Linq` gerekir):
```csharp
var kar = GameObject.Find("Koylu");
var smr = kar.GetComponentInChildren<SkinnedMeshRenderer>();
if (!kar.TryGetComponent<AudioSource>(out var src)) src = kar.AddComponent<AudioSource>(); // Unity nesnesinde ?? kullanma
var ls = kar.AddComponent<uLipSync.uLipSync>();
var yol = UnityEditor.AssetDatabase.FindAssets("t:uLipSync.Profile").Select(UnityEditor.AssetDatabase.GUIDToAssetPath).ToList();
ls.profile = UnityEditor.AssetDatabase.LoadAssetAtPath<uLipSync.Profile>(yol.FirstOrDefault(p => p.Contains("Male")) ?? yol[0]); // kadın sesi: "Female"
var bs = smr.gameObject.AddComponent<uLipSync.uLipSyncBlendShape>();
bs.skinnedMeshRenderer = smr;
bs.AddBlendShape("A", "Fcl_MTH_A"); bs.AddBlendShape("I", "Fcl_MTH_I"); bs.AddBlendShape("U", "Fcl_MTH_U");
bs.AddBlendShape("E", "Fcl_MTH_E"); bs.AddBlendShape("O", "Fcl_MTH_O"); bs.AddBlendShape("N", ""); bs.AddBlendShape("-", "");
UnityEditor.Events.UnityEventTools.AddPersistentListener(ls.onLipSyncUpdate, bs.OnLipSyncUpdate);
UnityEditor.EditorUtility.SetDirty(kar);
```
Profiller paketle gelir (`uLipSync-Profile-Sample-Male/Female`). Türkçe sesler a/e/ı/i/o/ö/u/ü -> A/E/I/I/O/O/U/U yaklaşık eşlenir; ek ayar gerekmez.

**B) Ağız şekli yoksa** ses şiddetiyle çene ya da kafa oynat. `Assets/Scripts/Animasyon/KonusmaCene.cs`:
```csharp
using UnityEngine;
public class KonusmaCene : MonoBehaviour {
    public Transform kemik;              // çene kemiği; yoksa kafa (J_Bip_C_Head)
    public Vector3 eksen = Vector3.right;
    public float aci = 12f, yumusak = 15f;
    Quaternion ilk; float hedef, v;
    void Awake() { if (kemik) ilk = kemik.localRotation; }
    public void OnLipSyncUpdate(uLipSync.LipSyncInfo info) { hedef = info.volume; }
    void LateUpdate() {                  // Animator'dan sonra çalışır
        if (!kemik) return;
        v = Mathf.Lerp(v, hedef, Time.deltaTime * yumusak);
        kemik.localRotation = ilk * Quaternion.AngleAxis(v * aci, eksen);
    }
}
```
A'daki gibi `uLipSync` ekle, `uLipSyncBlendShape` yerine `KonusmaCene`'yi bağla (`AddPersistentListener(ls.onLipSyncUpdate, cene.OnLipSyncUpdate)`). Kafa kullanıyorsan `aci` 3-5 olsun, yoksa karakter kafa sallar gibi görünür.

Repliği çal: `AudioSource.clip` = seslendirme wav'ı, `Play()`. Sinematikte (Timeline) aynı AudioSource'u AudioTrack'e bağla; uLipSync çalan sesi kendisi dinler.

## 6. Bitti demeden
1. `read_console` temiz.
2. Play: `manage_animation` `animator_*` ile her parametreyi tetikle, `animator_get_info` ile beklenen duruma geçtiğini gör.
3. Hareketi resimle. `manage_camera` `view_target` ile sahte kamera çeker, yanıltır; bunun yerine kareleri kendin çiz (`execute_code`, karakteri 31. katmana al, yalnız onu gören geçici kamera; kamera her karede kalçayı izler, yoksa yürüme/koşu gibi ilerleyen klipte karakter kareden çıkar):
```csharp
var go = (UnityEngine.GameObject)UnityEngine.Object.Instantiate(UnityEditor.AssetDatabase.LoadAssetAtPath<UnityEngine.GameObject>("Assets/Modeller/goblin-iskeletli.fbx"));
foreach (var t in go.GetComponentsInChildren<UnityEngine.Transform>()) t.gameObject.layer = 31;
UnityEngine.AnimationClip klip = null;
foreach (var o in UnityEditor.AssetDatabase.LoadAllAssetsAtPath("Assets/Animasyon/kilic-savurma-1.fbx")) { var c = o as UnityEngine.AnimationClip; if (c != null && !c.name.StartsWith("__preview")) klip = c; }
var kam = new UnityEngine.GameObject("gecici_kam").AddComponent<UnityEngine.Camera>();
kam.cullingMask = 1 << 31; kam.clearFlags = UnityEngine.CameraClearFlags.SolidColor; kam.backgroundColor = UnityEngine.Color.gray;
var an = go.GetComponent<UnityEngine.Animator>();
var kalca = an != null && an.isHuman ? an.GetBoneTransform(UnityEngine.HumanBodyBones.Hips) : null;
var isik = new UnityEngine.GameObject("gecici_isik").AddComponent<UnityEngine.Light>(); isik.type = UnityEngine.LightType.Directional; isik.transform.rotation = UnityEngine.Quaternion.Euler(40, -30, 0);
var rt = new UnityEngine.RenderTexture(512, 512, 24); kam.targetTexture = rt;
var tex = new UnityEngine.Texture2D(2048, 512, UnityEngine.TextureFormat.RGB24, false);
for (int i = 0; i < 4; i++) {
  UnityEditor.AnimationMode.StartAnimationMode(); UnityEditor.AnimationMode.BeginSampling();
  UnityEditor.AnimationMode.SampleAnimationClip(go, klip, klip.length * i / 3f);
  UnityEditor.AnimationMode.EndSampling();
  var hedef = kalca != null ? new UnityEngine.Vector3(kalca.position.x, 1.1f, kalca.position.z) : new UnityEngine.Vector3(0, 1.1f, 0);
  kam.transform.position = hedef + new UnityEngine.Vector3(2.6f, 0.4f, 3.8f); kam.transform.LookAt(hedef); kam.Render();
  UnityEngine.RenderTexture.active = rt; tex.ReadPixels(new UnityEngine.Rect(0, 0, 512, 512), 512 * i, 0);
  UnityEditor.AnimationMode.StopAnimationMode();
}
UnityEngine.RenderTexture.active = null; tex.Apply();
System.IO.Directory.CreateDirectory("C:/Users/serve/Jarvis/OyunStudyo/ekran");
System.IO.File.WriteAllBytes("C:/Users/serve/Jarvis/OyunStudyo/ekran/kareler.png", tex.EncodeToPNG());
UnityEngine.Object.DestroyImmediate(kam.gameObject); UnityEngine.Object.DestroyImmediate(isik.gameObject); UnityEngine.Object.DestroyImmediate(go); rt.Release();
return "tamam";
```
   PNG'yi `read_file` ile aç ve bak; yolunu kullanıcıya ver.
4. Hareketin akıcı ve güzel olup olmadığını sen bilemezsin: kullanıcıya Play'de denemesini söyle, "beğendin mi" diye sor. Beğenmezse başka hareket dene ya da yeniden üret.
5. Kullanılan dosyalar `KAYNAKLAR.md`'de olmalı.
