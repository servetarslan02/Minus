# Kaggle isi: Hunyuan3D-2 (2.0-turbo sekil + paint-turbo doku) ile gorselden GLB. Siparisi uret.py doldurur.
import json, os, re, subprocess, sys, time
SIPARIS = __SIPARIS__
KOMIT = "f8db63096c8282cb27354314d896feba5ba6ff8a"
t0 = time.time()
def calis(*k, **kw):
    print("$", " ".join(k), flush=True); subprocess.run(k, check=True, **kw)
nvcc = subprocess.run(["bash", "-lc", "nvcc --version || /usr/local/cuda/bin/nvcc --version"], capture_output=True, text=True).stdout
cu = re.search(r"release (\d+)\.(\d+)", nvcc)
print("nvcc", cu.group(0) if cu else "yok", flush=True)
indeks = {"12": "cu126", "13": "cu130"}.get(cu.group(1) if cu else "", "cu126")
os.environ["PATH"] = "/usr/local/cuda/bin:" + os.environ["PATH"]
os.environ["TORCH_CUDA_ARCH_LIST"] = "7.5"
calis(sys.executable, "-m", "pip", "install", "-q", "uv")
calis("git", "clone", "-q", "https://github.com/Tencent-Hunyuan/Hunyuan3D-2", "/tmp/h3")
calis("git", "-C", "/tmp/h3", "checkout", "-q", KOMIT)
calis("uv", "venv", "-q", "-p", "3.11", "/tmp/v")
py = "/tmp/v/bin/python"
calis("uv", "pip", "install", "-q", "-p", py, "torch==2.6.0", "torchvision==0.21.0", "--index-url", f"https://download.pytorch.org/whl/{indeks}")
calis("uv", "pip", "install", "-q", "-p", py, "-r", "requirements.txt", "setuptools", "wheel", cwd="/tmp/h3")
calis("uv", "pip", "install", "-q", "-p", py, "-e", ".", cwd="/tmp/h3")
doku_var = True
try:
    calis("uv", "pip", "install", "-q", "-p", py, "--no-build-isolation", ".", cwd="/tmp/h3/hy3dgen/texgen/custom_rasterizer")
    calis(py, "setup.py", "-q", "install", cwd="/tmp/h3/hy3dgen/texgen/differentiable_renderer")
except subprocess.CalledProcessError:
    doku_var = False
    print("UYARI: doku eklentisi derlenemedi; yalnizca sekil uretilecek", flush=True)
# Yeni transformers Dinov2 katman adlarini degistirdi (q_proj); Hunyuan3D-2 agirliklari eski adlarla. Kurulum sonunda sabitle;
# diffusers da ayni doneme (yeni surum yeni huggingface_hub ister, eski transformers onu geri ceker).
calis("uv", "pip", "install", "-q", "-p", py, "transformers==4.46.3", "diffusers==0.32.2", "huggingface_hub>=0.26,<0.30")
calis(py, "-c", "import transformers, diffusers, huggingface_hub as h; from hy3dgen.shapegen import Hunyuan3DDiTFlowMatchingPipeline; "
      "print('transformers', transformers.__version__, 'diffusers', diffusers.__version__, 'hub', h.__version__)", cwd="/tmp/h3")
print("kurulum", int(time.time() - t0), "sn", flush=True)
open("/tmp/siparis.json", "w").write(SIPARIS)
open("/tmp/h3/ic.py", "w").write(r'''
import base64, gc, io, json, os, sys, time, torch
from PIL import Image
from hy3dgen.rembg import BackgroundRemover
from hy3dgen.shapegen import Hunyuan3DDiTFlowMatchingPipeline, FaceReducer, FloaterRemover, DegenerateFaceRemover
s = json.load(open("/tmp/siparis.json")); doku_var = sys.argv[1] == "1"
os.makedirs("/kaggle/working/cikti", exist_ok=True); rapor = []
sekil = Hunyuan3DDiTFlowMatchingPipeline.from_pretrained("tencent/Hunyuan3D-2", subfolder="hunyuan3d-dit-v2-0-turbo")
sekil.enable_flashvdm()
rembg = BackgroundRemover(); isler = []
for i in s["istekler"]:
    t = time.time()
    try:
        img = Image.open(io.BytesIO(base64.b64decode(i["gorsel"]))).convert("RGBA")
        if img.getextrema()[3][0] == 255:
            img = rembg(img.convert("RGB"))
        mesh = sekil(image=img, num_inference_steps=5, octree_resolution=380, num_chunks=20000,
                     generator=torch.manual_seed(int(time.time()) % 2**31))[0]
        mesh = FloaterRemover()(mesh); mesh = DegenerateFaceRemover()(mesh)
        mesh = FaceReducer()(mesh, max_facenum=i.get("yuz", 20000))
        isler.append((i, img, mesh)); print(i["ad"], "sekil", int(time.time() - t), "sn", flush=True)
    except Exception as e:
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
del sekil; gc.collect(); torch.cuda.empty_cache()
boya = None
if doku_var and any(i.get("doku", True) for i, _, _ in isler):
    try:
        from hy3dgen.texgen import Hunyuan3DPaintPipeline
        boya = Hunyuan3DPaintPipeline.from_pretrained("tencent/Hunyuan3D-2", subfolder="hunyuan3d-paint-v2-0-turbo")
        boya.enable_model_cpu_offload()
    except Exception as e:
        print("UYARI: doku modeli yuklenemedi", repr(e)[:300], flush=True)
for i, img, mesh in isler:
    t = time.time(); not_ = ""
    if boya is not None and i.get("doku", True):
        try:
            mesh = boya(mesh, image=img)
        except Exception as e:
            not_ = "doku basarisiz: " + repr(e)[:200]
    elif i.get("doku", True):
        not_ = "dokusuz (doku eklentisi yok)"
    ad = i["ad"] + ".glb"; mesh.export("/kaggle/working/cikti/" + ad)
    img.save("/kaggle/working/cikti/" + i["ad"] + "-girdi.png")
    rapor.append({"ad": i["ad"], "tarif": i["tarif"] + (" / " + not_ if not_ else ""), "dosyalar": [ad, i["ad"] + "-girdi.png"],
                  "yuz": int(len(mesh.faces))})
    print(i["ad"], "doku", int(time.time() - t), "sn", not_, flush=True)
json.dump(rapor, open("/kaggle/working/cikti/rapor.json", "w"), ensure_ascii=False, indent=1)
''')
calis(py, "ic.py", "1" if doku_var else "0", cwd="/tmp/h3")
print("toplam", int(time.time() - t0), "sn")
