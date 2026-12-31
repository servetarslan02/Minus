# Kaggle isi: HY-Motion 1.0 (Tencent topluluk lisansi) ile metinden insansi iskelet hareketi (FBX). Siparisi uret.py doldurur.
import json, os, subprocess, sys, time
SIPARIS = __SIPARIS__
KOMIT = "c71ea6c694d8f221c742ff435d9447fa88f91707"
t0 = time.time()
def calis(*k, **kw):
    print("$", " ".join(k), flush=True); subprocess.run(k, check=True, **kw)
calis(sys.executable, "-m", "pip", "install", "-q", "uv")
# Kaggle imajinda git-lfs yok: resmi surum ikilisini SHA-256 dogrulamasiyla indir.
calis("bash", "-c", "cd /tmp && curl -fsSL -o git-lfs.tar.gz https://github.com/git-lfs/git-lfs/releases/download/v3.6.1/git-lfs-linux-amd64-v3.6.1.tar.gz"
      " && echo '2138d2e405a12f1a088272e06790b76699b79cb90d0317b77aafaf35de908d76  git-lfs.tar.gz' | sha256sum -c -"
      " && tar xzf git-lfs.tar.gz && cp /tmp/git-lfs-3.6.1/git-lfs /usr/local/bin/ && git lfs install --skip-repo")
calis("git", "clone", "-q", "https://github.com/Tencent-Hunyuan/HY-Motion-1.0", "/tmp/hm")
calis("git", "-C", "/tmp/hm", "checkout", "-q", KOMIT)
calis("git", "-C", "/tmp/hm", "lfs", "pull")
if os.path.getsize("/tmp/hm/stats/Mean.npy") < 1000:
    raise SystemExit("git-lfs dosyalari inmedi")
calis("sed", "-i", "s/PyYAML==6.0/PyYAML>=6.0.1/", "/tmp/hm/requirements.txt")
calis("uv", "venv", "-q", "-p", "3.11", "/tmp/v")
py = "/tmp/v/bin/python"
calis("uv", "pip", "install", "-q", "-p", py, "--index-strategy", "unsafe-best-match", "-r", "requirements.txt", "wrapt", "protobuf", cwd="/tmp/hm")
print("kurulum", int(time.time() - t0), "sn", flush=True)
calis(py, "-c", """
from huggingface_hub import snapshot_download as s
s("tencent/HY-Motion-1.0", allow_patterns=["HY-Motion-1.0/*"], local_dir="ckpts/tencent")
s("openai/clip-vit-large-patch14", local_dir="ckpts/clip-vit-large-patch14", allow_patterns=["*.json", "*.txt", "*.safetensors"])
s("Qwen/Qwen3-8B", local_dir="ckpts/Qwen3-8B")
""", cwd="/tmp/hm")
print("indirme", int(time.time() - t0), "sn", flush=True)
open("/tmp/siparis.json", "w").write(SIPARIS)
open("/tmp/hm/ic.py", "w").write(r'''
import glob, json, os, shutil, time, torch, transformers
os.environ["USE_HF_MODELS"] = "0"
# Qwen3-8B metin kodlayici bf16'da 16 GB; T4'e sigmasi icin 4 bit (nf4) yuklenir.
_asil = transformers.AutoModelForCausalLM.from_pretrained
def _dort_bit(yol, *a, **kw):
    if "Qwen" in str(yol):
        kw.pop("torch_dtype", None)
        kw["quantization_config"] = transformers.BitsAndBytesConfig(load_in_4bit=True, bnb_4bit_quant_type="nf4",
                                                                     bnb_4bit_compute_dtype=torch.float16)
        kw["device_map"] = {"": 0}
    return _asil(yol, *a, **kw)
transformers.AutoModelForCausalLM.from_pretrained = _dort_bit
from hymotion.utils.t2m_runtime import T2MRuntime
s = json.load(open("/tmp/siparis.json"))
rt = T2MRuntime(config_path="ckpts/tencent/HY-Motion-1.0/config.yml", ckpt_name="ckpts/tencent/HY-Motion-1.0/latest.ckpt",
                device_ids=[0], disable_prompt_engineering=True)
if not rt.fbx_available:
    raise SystemExit("FBX SDK yuklenemedi")
os.makedirs("/kaggle/working/cikti", exist_ok=True); rapor = []
for i in s["istekler"]:
    t = time.time(); dosyalar = []
    try:
        poz = {}
        for n in range(1, i.get("adet", 2) + 1):
            # HY-Motion bazen klibi yerde/cokmus baslatir (olum klibi 1. karede yerdeydi). Ayakta baslamasi
            # gereken klipte ilk karede dikey boy (eklemler kalcaya gorelidir, Y yukari: en yuksek - en alcak eklem;
            # ayakta ~1.4-1.5 m, yatarken ~0.5) 1.1 m altindaysa baska tohum denenir.
            for deneme in range(4):
                tohum = (int(time.time()) + n * 7 + deneme * 101) % 100000
                _, fbx, cikti = rt.generate_motion(text=i["tarif"], seeds_csv=str(tohum), duration=float(i.get("sure", 3)),
                                                   cfg_scale=5.0, output_format="fbx", output_dir="/tmp/out",
                                                   output_filename=f"{i['ad']}-{n}", original_text=i["tarif"])
                y = cikti["keypoints3d"][0, :, :, 1]
                boy = y.max(dim=1).values - y.min(dim=1).values
                p = {"boy_ilk": round(float(boy[0]), 2), "boy_son": round(float(boy[-1]), 2),
                     "boy_en_cok": round(float(boy.max()), 2), "tohum": tohum}
                print(i["ad"], n, p, flush=True)
                if not i.get("ayakta", True) or p["boy_ilk"] >= 1.1:
                    break
            if i.get("ayakta", True) and p["boy_ilk"] < 1.1:
                p["uyari"] = "ilk karede ayakta degil (boy %.2f m)" % p["boy_ilk"]
            fbx_list = [f for f in fbx if f.endswith(".fbx")]
            if not fbx_list:
                raise RuntimeError(f"FBX ciktisi uretilemedi: {i['ad']}-{n}")
            kaynak = fbx_list[0]
            ad = f"{i['ad']}-{n}.fbx"; shutil.copy(kaynak, "/kaggle/working/cikti/" + ad); dosyalar.append(ad)
            poz[ad] = p
            torch.cuda.empty_cache()
        rapor.append({"ad": i["ad"], "tarif": i["tarif"], "dosyalar": dosyalar, "poz": poz})
    except Exception as e:
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
    print(i["ad"], int(time.time() - t), "sn", flush=True)
json.dump(rapor, open("/kaggle/working/cikti/rapor.json", "w"), ensure_ascii=False, indent=1)
''')
calis(py, "ic.py", cwd="/tmp/hm")
print("toplam", int(time.time() - t0), "sn")
