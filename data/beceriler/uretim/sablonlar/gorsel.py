# Kaggle isi: Z-Image-Turbo (Apache-2.0) ile gorsel. Siparisi uret.py doldurur.
import json, os, subprocess, sys, time
os.environ["PYTORCH_CUDA_ALLOC_CONF"] = "expandable_segments:True"
SIPARIS = json.loads(__SIPARIS__)
t0 = time.time()
subprocess.run([sys.executable, "-m", "pip", "install", "-q", "diffusers==0.43.0", "transformers", "accelerate", "rembg[gpu]"], check=True)
import torch
from diffusers import ZImagePipeline
print("kurulum", int(time.time() - t0), "sn", flush=True)
pipe = ZImagePipeline.from_pretrained("Tongyi-MAI/Z-Image-Turbo", torch_dtype=torch.bfloat16)
# T4 (14,5 GB) icin: agirliklar fp8 saklanir, hesap bf16
pipe.transformer.enable_layerwise_casting(storage_dtype=torch.float8_e4m3fn, compute_dtype=torch.bfloat16)
pipe.enable_model_cpu_offload()
pipe.vae.enable_tiling()
os.makedirs("/kaggle/working/cikti", exist_ok=True)
rapor = []
for i in SIPARIS["istekler"]:
    t = time.time()
    dosyalar = []
    try:
        for n in range(i.get("adet", 1)):
            g = torch.Generator("cuda").manual_seed(int(time.time() * 1000) % 2**31)
            img = pipe(prompt=i["tarif"], width=i.get("genislik", 1024), height=i.get("yukseklik", 1024),
                       num_inference_steps=9, guidance_scale=0.0, generator=g).images[0]
            if i.get("seffaf"):
                from rembg import remove
                img = remove(img)
            ad = f"{i['ad']}-{n + 1}.png"
            img.save(f"/kaggle/working/cikti/{ad}")
            dosyalar.append(ad)
        rapor.append({"ad": i["ad"], "tarif": i["tarif"], "dosyalar": dosyalar})
    except Exception as e:
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
    print(i["ad"], int(time.time() - t), "sn", flush=True)
json.dump(rapor, open("/kaggle/working/cikti/rapor.json", "w"), ensure_ascii=False, indent=1)
print("toplam", int(time.time() - t0), "sn")
