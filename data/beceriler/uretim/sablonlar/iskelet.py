# Kaggle isi: UniRig (MIT) ile 3B modele otomatik iskelet + agirlik (skin). Insan icin VRoid kemik adlari
# (Unity Humanoid otomatik eslesir). Girdi GLB/FBX, cikti dokulu FBX + GLB. Siparisi uret.py doldurur.
import base64, json, os, shutil, subprocess, sys, time
SIPARIS = json.loads(__SIPARIS__)
KOMIT = "6793c6640ff01c8fb389f3993434124bb43d2933"
t0 = time.time()
def calis(*k, **kw):
    print("$", " ".join(k), flush=True); subprocess.run(k, check=True, **kw)
subprocess.run(
    ["apt-get", "install", "-y", "-qq", "libxrender1", "libxi6", "libxkbcommon0", "libsm6", "libgl1"],
    check=True,
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
calis(sys.executable, "-m", "pip", "install", "-q", "uv")
calis("git", "clone", "-q", "https://github.com/VAST-AI-Research/UniRig", "/tmp/ur")
calis("git", "-C", "/tmp/ur", "checkout", "-q", KOMIT)
calis("uv", "venv", "-q", "--seed", "-p", "3.11", "/tmp/v")
py = "/tmp/v/bin/python"
calis("uv", "pip", "install", "-q", "-p", py, "torch==2.4.1", "torchvision==0.19.1", "--index-url", "https://download.pytorch.org/whl/cu121")
# flash_attn T4'te (sm75) calismaz; yerine asagidaki uyumlu katman konur.
calis("sed", "-i", "/flash_attn/d", "/tmp/ur/requirements.txt")
calis("uv", "pip", "install", "-q", "-p", py, "-r", "requirements.txt", "spconv-cu120", "psutil", cwd="/tmp/ur")
calis("uv", "pip", "install", "-q", "-p", py, "torch_scatter", "torch_cluster", "-f", "https://data.pyg.org/whl/torch-2.4.0+cu121.html")
calis("uv", "pip", "install", "-q", "-p", py, "numpy==1.26.4")
os.makedirs("/tmp/ur/flash_attn/modules", exist_ok=True)
open("/tmp/ur/flash_attn/__init__.py", "w").close()
open("/tmp/ur/flash_attn/modules/__init__.py", "w").close()
# flash_attn.modules.mha.MHA'nin capraz dikkat yolu; agirlik adlari (Wq, Wkv, out_proj) ayni, hesap SDPA ile.
open("/tmp/ur/flash_attn/modules/mha.py", "w").write('''
import torch.nn as nn, torch.nn.functional as F
class MHA(nn.Module):
    def __init__(self, embed_dim, num_heads, cross_attn=False, **kw):
        super().__init__()
        assert cross_attn
        self.h, self.d = num_heads, embed_dim // num_heads
        self.Wq = nn.Linear(embed_dim, embed_dim)
        self.Wkv = nn.Linear(embed_dim, 2 * embed_dim)
        self.out_proj = nn.Linear(embed_dim, embed_dim)
    def forward(self, x, x_kv=None, **kw):
        x_kv = x if x_kv is None else x_kv
        q = self.Wq(x).unflatten(-1, (self.h, self.d)).transpose(-3, -2)
        k, v = self.Wkv(x_kv).unflatten(-1, (2, self.h, self.d)).unbind(-3)
        o = F.scaled_dot_product_attention(q, k.transpose(-3, -2), v.transpose(-3, -2))
        return self.out_proj(o.transpose(-3, -2).flatten(-2))
''')
# T4: bf16 yok -> fp32; flash_attention_2 yok -> eager; pyrender ekransiz calismaz -> open3d.
calis("sed", "-i", "s/precision: bf16-mixed/precision: 32/", "configs/task/quick_inference_skeleton_articulationxl_ar_256.yaml",
      "configs/task/quick_inference_unirig_skin.yaml", cwd="/tmp/ur")
calis("sed", "-i", "s/_attn_implementation: flash_attention_2/_attn_implementation: eager/", "configs/model/unirig_ar_350m_1024_81920_float32.yaml", cwd="/tmp/ur")
calis("sed", "-i", "s/backend: pyrender/backend: open3d/", "configs/transform/inference_skin_transform.yaml", cwd="/tmp/ur")
calis("sed", "-i", "s/  __target__: ptv3obj/  __target__: ptv3obj\\n  enable_flash: False\\n  upcast_attention: True\\n  upcast_softmax: True/",
      "configs/model/unirig_skin.yaml", cwd="/tmp/ur")
# FBX dokulari icine gomulsun (Unity tek dosyadan malzemeyi alir).
calis("sed", "-i", "s/add_leaf_bones=True)/add_leaf_bones=True, path_mode='COPY', embed_textures=True)/", "src/inference/merge.py", cwd="/tmp/ur")
# Model insan sinifinda parca (body/hand) belirtip daha az kemik uretebiliyor; UniRig o zaman assert ile hic cikti yazmaz.
# Sigmayan parcalar (cogu zaman parmaklar) atlanir, kalan kemikler bone_N olur.
p = "/tmp/ur/src/data/order.py"; k = open(p).read()
k = k.replace("""            if cls in self.parts and part in self.parts[cls]:
                names.extend(self.parts[cls][part])""", """            if cls in self.parts and part in self.parts[cls]:
                if len(names) + len(self.parts[cls][part]) > num_bones:
                    break
                names.extend(self.parts[cls][part])""")
assert "> num_bones:" in k, "order.py yamasi tutmadi"
open(p, "w").write(k)
print("kurulum", int(time.time() - t0), "sn", flush=True)
# UniRig insan iskeletinde govde kemiklerini (Hips/Spine/Neck) govdenin disina, sirta koyabiliyor ve ayaga/kalcaya bagli
# adsiz kemikler uretiyor; agirliklar da buna gore bozuk cikiyor (olculdu: goblin, 13 Kasim). Agirliktan once duzeltilir.
open("/tmp/duzelt.py", "w").write(r'''# UniRig insan iskeleti duzeltmesi: govde kemiklerini kesitin derinlik ortasina tasir; ek kemikleri (pelerin, kuyruk, sac)
# govde disindaysa icine ceker ve en yakin govde kemigine baglar (UniRig onlari ayaga/kalcaya baglayabiliyor).
import sys
import bpy
import numpy as np
from mathutils import Vector

kaynak, hedef = sys.argv[-2], sys.argv[-1]
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.fbx(filepath=kaynak)
arm = next(o for o in bpy.context.scene.objects if o.type == "ARMATURE")
V = np.concatenate([np.array([tuple(o.matrix_world @ v.co) for v in o.data.vertices])
                    for o in bpy.context.scene.objects if o.type == "MESH"])
ext = V.max(0) - V.min(0)
# Blender: Z yukari, X yanal, Y derinlik (FBX ice aktarimi boyle cevirir)
yukari, yanal, derin = 2, 0, 1
boy = ext[yukari]
print("boyut", np.round(ext, 3), flush=True)


def kesit(p):
    for r in (0.015, 0.03, 0.06):
        s = (np.abs(V[:, yukari] - p[yukari]) < r * boy) & (np.abs(V[:, yanal] - p[yanal]) < 2 * r * boy)
        if s.sum() >= 10:
            return float(V[s, derin].min()), float(V[s, derin].max())
    return None


def orta(p):
    k, q = kesit(p), Vector(p)
    if k:
        q[derin] = (k[0] + k[1]) / 2
    return q


def icine(p):
    k, q = kesit(p), Vector(p)
    if k:
        q[derin] = min(max(q[derin], k[0]), k[1])
    return q


bpy.context.view_layer.objects.active = arm
bpy.ops.object.mode_set(mode="EDIT")
eb = arm.data.edit_bones


def govde(b):
    return b.name.startswith("J_Bip_") and not b.name.endswith("_end")


def parmak(b):
    while b is not None:
        if b.name.endswith("_Hand"):
            return True
        b = b.parent
    return False


M, Mi = arm.matrix_world.copy(), arm.matrix_world.inverted()


ekler = [b for b in eb if not govde(b) and not parmak(b) and (b.parent is None or govde(b.parent))]
for b in ekler:
    b.use_connect = False

yeni = {b.name: (Mi @ (orta if govde(b) else icine)(M @ b.head), Mi @ (orta if govde(b) else icine)(M @ b.tail)) for b in eb}
for b in eb:
    eski = M @ b.head
    b.head, b.tail = yeni[b.name]
    if b.name.startswith("J_Bip_C") or b.name.endswith(("Hand", "Foot")):
        print(b.name, "derinlik", round(eski[derin], 3), "->", round((M @ b.head)[derin], 3), flush=True)

for b in ekler:
    yakin = min((g for g in eb if govde(g)), key=lambda g: (g.head - b.head).length)
    print("ek", b.name, (b.parent.name if b.parent else "-"), "->", yakin.name, flush=True)
    b.parent = yakin

# UniRig ucu tek cocuga baglar; ek kemik ayaktan gogse baglanmissa ayak parmagi kemigi gogse uzanir ve
# agirlik o uzun kemige gider. Govde/parmak cocugu kalmayan govde kemiginin ucu kendi yonunde kisaltilir.
for b in eb:
    if govde(b) and b.parent and not any(govde(c) or parmak(c) for c in b.children):
        b.tail = b.head + (b.head - b.parent.head).normalized() * 0.04 * boy / M.to_scale()[0]
        for c in b.children:
            c.use_connect = False
bpy.ops.object.mode_set(mode="OBJECT")
bpy.ops.export_scene.fbx(filepath=hedef, check_existing=False, add_leaf_bones=False)
print("yazildi", hedef, flush=True)
''')
# Bukme testi: kenarlarin %0.5'inden fazlasi 3 kattan cok uzarsa agirlik bozuk (olculdu: bozuk goblin %4.7, saglam %0.06).
open("/tmp/sina.py", "w").write(r'''# Iskeletli modeli bukup deriyi olcer: kol/bacak/govde kemikleri dondurulur, kenar uzamasi hesaplanir.
# Bozuk agirlik (deri yanlis kemige bagli) buyuk uzama verir. Cikti tek satir JSON.
import json
import math
import sys
import bpy
import numpy as np

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.fbx(filepath=sys.argv[-1])
arm = next(o for o in bpy.context.scene.objects if o.type == "ARMATURE")
mesler = [o for o in bpy.context.scene.objects if o.type == "MESH"]
POZ = {"UpperArm": (0, 0, 50), "LowerArm": (0, 40, 0), "UpperLeg": (40, 0, 0), "LowerLeg": (-50, 0, 0),
       "Spine": (25, 0, 0), "Neck": (0, 0, 25), "Head": (20, 0, 0)}


def kenarlar():
    dg = bpy.context.evaluated_depsgraph_get()
    out = []
    for o in mesler:
        e = o.evaluated_get(dg)
        m = e.to_mesh()
        v = np.array([tuple(e.matrix_world @ x.co) for x in m.vertices])
        k = np.array([tuple(x.vertices) for x in m.edges])
        out.append(np.linalg.norm(v[k[:, 0]] - v[k[:, 1]], axis=1))
        e.to_mesh_clear()
    return np.concatenate(out)


once = kenarlar()
dondu = []
insan = any(pb.name.startswith("J_Bip_") for pb in arm.pose.bones)
for pb in arm.pose.bones:
    if not insan:
        # Insan disi iskelet: adlar yok; her kemik biraz bukulur (esik insan icin olculdu, burada yalniz bilgi)
        pb.rotation_mode = "XYZ"
        pb.rotation_euler = (math.radians(15), 0, 0)
        dondu.append(pb.name)
        continue
    for ad, (x, y, z) in POZ.items():
        if pb.name.endswith("_" + ad) or pb.name == "J_Bip_C_" + ad:
            pb.rotation_mode = "XYZ"
            pb.rotation_euler = (math.radians(x), math.radians(y), math.radians(z))
            dondu.append(pb.name)
bpy.context.view_layer.update()
sonra = kenarlar()
oran = sonra / np.maximum(once, 1e-9)
print(json.dumps({"insan": insan, "donen": len(dondu), "kenar": int(len(oran)), "en_cok": round(float(oran.max()), 2),
                  "p999": round(float(np.percentile(oran, 99.9)), 2),
                  "uzun3x": round(float((oran > 3).mean() * 100), 3)}))
''')

# Unity Humanoid icin gerekli govde kemikleri (VRoid adlari)
GOVDE = [f"J_Bip_{y}_{a}" for y in "LR" for a in ("UpperArm", "LowerArm", "Hand", "UpperLeg", "LowerLeg", "Foot")] +         ["J_Bip_C_Hips", "J_Bip_C_Spine", "J_Bip_C_Head"]
ortam = dict(os.environ, PATH="/tmp/v/bin:" + os.environ["PATH"], PYTHONPATH="/tmp/ur")
os.makedirs("/kaggle/working/cikti", exist_ok=True); rapor = []
for i in SIPARIS["istekler"]:
    t = time.time(); dosyalar = []
    try:
        cls = "vroid" if i.get("insan", True) else "articulationxl"
        calis("sed", "-i", f"s/assign_cls: .*/assign_cls: {cls}/", "configs/system/ar_inference_articulationxl.yaml", cwd="/tmp/ur")
        d = f"/tmp/is/{i['ad']}"; os.makedirs(d, exist_ok=True)
        girdi = f"{d}/girdi.{i.get('uzanti', 'glb')}"
        open(girdi, "wb").write(base64.b64decode(i["model"]))
        # UniRig betikleri hata olsa da 0 doner ("done"); her adimin ciktisini kendimiz denetleriz.
        def b(adim, cikti, *k):
            calis("bash", *k, cwd="/tmp/ur", env=ortam)
            if not os.path.exists(cikti) or os.path.getsize(cikti) == 0:
                raise RuntimeError(f"{adim} basarisiz ({os.path.basename(cikti)} yok); gunlukte 'Error' satirina bak")
        # Uretim rastgele (do_sample). Govde kemikleri tam iskelet bulunana kadar tohum ilerler; her iskelet duzeltilir,
        # agirliklanir ve bukme testinden gecer. En fazla 3 tam deneme; testi gecen ilk sonuc, yoksa en iyisi verilir.
        tohum, deneme, en_iyi = int(i.get("tohum", 12345)), 0, None
        while deneme < 3 and tohum < int(i.get("tohum", 12345)) + 12:
            for f in ("iskelet.fbx", "iskelet-duz.fbx", "skin.fbx", "aday.fbx"):
                if os.path.exists(f"{d}/{f}"):
                    os.remove(f"{d}/{f}")
            calis("bash", "launch/inference/generate_skeleton.sh", "--input", girdi, "--output", f"{d}/iskelet.fbx",
                  "--seed", str(tohum), cwd="/tmp/ur", env=ortam)
            tohum += 1
            if not os.path.exists(f"{d}/iskelet.fbx") or os.path.getsize(f"{d}/iskelet.fbx") == 0:
                print("tohum", tohum - 1, ": iskelet yok", flush=True); continue
            if cls == "vroid":
                veri = open(f"{d}/iskelet.fbx", "rb").read()
                eksik = [g for g in GOVDE if g.encode() not in veri]
                print("tohum", tohum - 1, ": eksik govde kemigi", eksik, flush=True)
                if eksik:
                    continue
            deneme += 1
            iskelet = f"{d}/iskelet.fbx"
            if cls == "vroid":
                calis(py, "/tmp/duzelt.py", iskelet, f"{d}/iskelet-duz.fbx", cwd="/tmp/ur", env=ortam)
                iskelet = f"{d}/iskelet-duz.fbx"
            b("agirlik", f"{d}/skin.fbx", "launch/inference/generate_skin.sh", "--input", iskelet, "--output", f"{d}/skin.fbx")
            b("birlestirme", f"{d}/aday.fbx", "launch/inference/merge.sh", "--source", f"{d}/skin.fbx",
              "--target", girdi, "--output", f"{d}/aday.fbx")
            r = subprocess.run([py, "/tmp/sina.py", f"{d}/aday.fbx"], capture_output=True, text=True, env=ortam)
            satir = [x for x in r.stdout.splitlines() if x.startswith("{")]
            olcu = json.loads(satir[-1]) if satir else {"uzun3x": 100.0, "hata": r.stderr[-300:]}
            print("deneme", deneme, "tohum", tohum - 1, "bukme", olcu, flush=True)
            if en_iyi is None or olcu["uzun3x"] < en_iyi["uzun3x"]:
                en_iyi = dict(olcu, tohum=tohum - 1)
                shutil.copy(f"{d}/skin.fbx", f"{d}/en-iyi-skin.fbx")
            if olcu["uzun3x"] <= 0.5:
                break
        if en_iyi is None:
            raise RuntimeError("iskelet basarisiz: 12 tohumda kullanilir iskelet cikmadi (girdi T-poz insansi mi? --genel dene)")
        for uz in ("fbx", "glb"):
            ad = f"{i['ad']}-iskeletli.{uz}"
            b("birlestirme", f"/kaggle/working/cikti/{ad}", "launch/inference/merge.sh", "--source", f"{d}/en-iyi-skin.fbx",
              "--target", girdi, "--output", f"/kaggle/working/cikti/{ad}")
            dosyalar.append(ad)
        # Unity FBX'e gomulu dokuyu almiyor; GLB'deki ilk gorsel ayri dosya olarak verilir.
        with open(f"/kaggle/working/cikti/{i['ad']}-iskeletli.glb", "rb") as _gf:
            g = _gf.read()
        if len(g) >= 28 and g[:4] == b"glTF":
            n = int.from_bytes(g[12:16], "little")
            bin_off = 20 + n + 8
            if n > 0 and 20 + n <= len(g) and bin_off <= len(g):
                j = json.loads(g[20:20 + n])
                ikili = g[bin_off:]
                if j.get("images"):
                    im = j["images"][0]
                    bv = j["bufferViews"][im["bufferView"]]
                    o = int(bv.get("byteOffset", 0))
                    bl = int(bv.get("byteLength", 0))
                    if o >= 0 and bl > 0 and o + bl <= len(ikili):
                        ad = f"{i['ad']}-iskeletli-doku." + ("jpg" if "jpeg" in im.get("mimeType", "") else "png")
                        with open(f"/kaggle/working/cikti/{ad}", "wb") as _df:
                            _df.write(ikili[o:o + bl])
                        dosyalar.append(ad)
        esik = 0.5 if en_iyi.get("insan", True) else 2.0
        if en_iyi["uzun3x"] > esik:
            uyari = (f"bukme testi gecmedi: kenarlarin %{en_iyi['uzun3x']}'i 3 kattan fazla uzuyor (esik %{esik}); "
                     "agirliklar bozuk olabilir, Unity'de animasyon karesini resimleyip bak")
        else:
            uyari = None
        rapor.append({"ad": i["ad"], "tarif": f"[{cls}] {i.get('tarif', '')}", "dosyalar": dosyalar,
                      "bukme": en_iyi, **({"uyari": uyari} if uyari else {})})
    except Exception as e:
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
    print(i["ad"], int(time.time() - t), "sn", flush=True)
json.dump(rapor, open("/kaggle/working/cikti/rapor.json", "w"), ensure_ascii=False, indent=1)
print("toplam", int(time.time() - t0), "sn")
