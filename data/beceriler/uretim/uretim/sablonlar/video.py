# Kaggle isi: Wan2.2-TI2V-5B (Apache-2.0) ile metinden veya gorselden kisa video (mp4). Siparisi uret.py doldurur.
import base64, io, json, os, subprocess, sys, time
os.environ["PYTORCH_CUDA_ALLOC_CONF"] = "expandable_segments:True"
SIPARIS = json.loads(__SIPARIS__)
t0 = time.time()
subprocess.run([sys.executable, "-m", "pip", "install", "-q", "diffusers==0.43.0", "transformers", "accelerate", "ftfy",
                "imageio", "imageio-ffmpeg"], check=True)
import torch
from PIL import Image
from diffusers import AutoencoderKLWan, WanPipeline, WanImageToVideoPipeline, WanTransformer3DModel
from diffusers.utils import export_to_video
print("kurulum", int(time.time() - t0), "sn", flush=True)
MODEL = "Wan-AI/Wan2.2-TI2V-5B-Diffusers"
OLUMSUZ = ("blurry, low quality, distorted, deformed, extra limbs, bad anatomy, jitter, flicker, static frame, "
           "watermark, text, subtitles, overexposed, worst quality")
vae = AutoencoderKLWan.from_pretrained(MODEL, subfolder="vae", torch_dtype=torch.float32)
boru = {}
def al(gorselli):
    if gorselli not in boru:
        boru.clear(); torch.cuda.empty_cache()
        sinif = WanImageToVideoPipeline if gorselli else WanPipeline
        # T4 bf16'da verimli attention calistiramiyor (13 GB isteyip tasiyor): transformer fp16.
        # Grup aktarimi sabit bellekte cift kopya tutup 30 GB RAM'i dolduruyor; model sirayla GPU'ya gelir.
        tr = WanTransformer3DModel.from_pretrained(MODEL, subfolder="transformer", torch_dtype=torch.float16)
        p = sinif.from_pretrained(MODEL, vae=vae, transformer=tr, torch_dtype=torch.bfloat16)
        p.enable_model_cpu_offload(); p.vae.enable_tiling()
        boru[gorselli] = p
    return boru[gorselli]
os.makedirs("/kaggle/working/cikti", exist_ok=True)
rapor = []
for i in SIPARIS["istekler"]:
    t = time.time(); dosyalar = []
    try:
        g, y = i.get("genislik", 832), i.get("yukseklik", 480)
        kare = int(i.get("sure", 5) * 24) // 4 * 4 + 1
        ek = {}
        if i.get("gorsel"):
            img = Image.open(io.BytesIO(base64.b64decode(i["gorsel"]))).convert("RGB").resize((g, y))
            ek["image"] = img
        p = al(bool(ek))
        for n in range(1, i.get("adet", 1) + 1):
            gen = torch.Generator("cuda").manual_seed(int(time.time() * 1000) % 2**31)
            kareler = p(prompt=i["tarif"], negative_prompt=OLUMSUZ, width=g, height=y, num_frames=kare,
                        guidance_scale=5.0, num_inference_steps=i.get("adim", 40), generator=gen, **ek).frames[0]
            ad = f"{i['ad']}-{n}.mp4"
            export_to_video(kareler, f"/kaggle/working/cikti/{ad}", fps=24)
            dosyalar.append(ad)
            print(ad, int(time.time() - t), "sn", flush=True)
        rapor.append({"ad": i["ad"], "tarif": i["tarif"], "dosyalar": dosyalar})
    except Exception as e:
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
    print(i["ad"], int(time.time() - t), "sn", flush=True)
json.dump(rapor, open("/kaggle/working/cikti/rapor.json", "w"), ensure_ascii=False, indent=1)
print("toplam", int(time.time() - t0), "sn")
