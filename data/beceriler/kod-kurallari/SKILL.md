---
name: kod-kurallari
description: "Unity C# script yazarken kurallar: yapı, adlandırma, performans, derleme hatası döngüsü."
metadata:
  version: "1.0"
---

# Unity C# kuralları

- Script `Assets/Scripts/<Alan>/` altında, dosya adı = sınıf adı (`PlayerMovement.cs`). Namespace gerekmez.
- `UnityEditor` kullanan script yalnızca `Editor` klasöründe durur. Klasörde asmdef varsa `Editor` alt klasörüne `includePlatforms: ["Editor"]` olan ayrı asmdef koy (oyun asmdef'ine referanslı); yoksa oyun derlemesi (build) bozulur. Paket asmdef adlarını (`Unity.ProBuilder`, `Unity.Cinemachine`, `Unity.AI.Navigation`, `Unity.InputSystem`, `Unity.TextMeshPro`) referanslara ekle.
- Bir script tek iş yapar (hareket, can, kamera ayrı). Bileşenler arası bağı `[SerializeField]` alanıyla kur; `Find`/`GameObject.Find` Update içinde yasak.
- `Update`'te ağır iş yok: `GetComponent` Awake'te önbelleğe al; fizik `FixedUpdate`'te; zaman `Time.deltaTime` ile.
- Alanlar `private` + `[SerializeField]`; ayarlanabilir sayıları (hız, can) public alan yerine bu şekilde aç ki Inspector'dan değişsin.
- Yeni Input System yoksa eski `Input.GetAxis` kullan; paket eklemeden önce kullanıcıya haber ver.
- `Debug.Log` ile ilerlemeyi bırakma; iş bitince gereksiz log'u sil.

## Paket API'si: tahmin etme
Paket sınıf/namespace adını hafızadan yazma; sürümler değişti. Emin değilsen önce kaynağa bak:
`Library/PackageCache` içinde `grep -rn "class <Ad> " --include=*.cs` ve dosyanın `namespace` satırı.
Doğrulanmış adlar (Deneme sürümleri):
- ProBuilder: `using UnityEngine.ProBuilder;` → `ShapeGenerator.GenerateCube(PivotLocation.Center, new Vector3(x, y, z))` (`ProBuilderMesh` döner). `ProBuilder`/`PBMesh` diye bir şey yok.
- Cinemachine 3: `using Unity.Cinemachine;` → `CinemachineCamera`, `CinemachineFollow`, `CinemachineThirdPersonFollow`, `CinemachineBrain`. Eski `Cinemachine` namespace'i yok; `CinemachineVirtualCamera` eskimiş, kullanma. Takip kamerası: `var cam = go.AddComponent<CinemachineCamera>(); cam.Follow = oyuncu; go.AddComponent<CinemachineThirdPersonFollow>();` (ana kamerada `CinemachineBrain`).
- AI Navigation: `using Unity.AI.Navigation;` → `NavMeshSurface.BuildNavMesh()`; ajan `UnityEngine.AI.NavMeshAgent`.
- Input System: `using UnityEngine.InputSystem;` → `Keyboard.current`, `Mouse.current`.
Aynı derleme hatası 2 kez gelirse tahmini bırak, kaynağa bak.

## Döngü
Köprü ve dosya araçları C#'ı kendisi denetler: yanlış namespace'li kod reddedilir (`KOD GONDERILMEDI`), yazılan script derlenip hatalar cevaba eklenir (`DERLEME HATASI`). Bu satırları görmezden gelme.
`create_script` → `validate_script` → `refresh_unity` → `read_console`. Derleme hatası varsa satır numarasını oku, yalnızca o kısmı `apply_text_edits` ile düzelt; tüm dosyayı yeniden yazma. 3 denemede düzelmezse dur, hatayı kullanıcıya göster.
