# Kaggle isi: MMAudio (kod MIT, agirliklar CC-BY-NC 4.0) ile metinden ses efekti. Siparisi uret.py doldurur.
import glob, json, os, subprocess, sys, time
SIPARIS = __SIPARIS__
KOMIT = "974010a026c731054592d8f777218bd9d85a6c24"
t0 = time.time()
def calis(*k, **kw):
    print("$", " ".join(k), flush=True); subprocess.run(k, check=True, **kw)
calis(sys.executable, "-m", "pip", "install", "-q", "uv")
calis("git", "clone", "-q", "https://github.com/hkchengrex/MMAudio", "/tmp/mm")
calis("git", "-C", "/tmp/mm", "checkout", "-q", KOMIT)
calis("uv", "venv", "-q", "-p", "3.11", "/tmp/v")
py = "/tmp/v/bin/python"
calis("uv", "pip", "install", "-q", "-p", py, "torch", "torchvision", "torchaudio", "--index-url", "https://download.pytorch.org/whl/cu126")
calis("uv", "pip", "install", "-q", "-p", py, "-e", ".", "soundfile", cwd="/tmp/mm")
print("kurulum", int(time.time() - t0), "sn", flush=True)
s = json.loads(SIPARIS)
os.makedirs("/kaggle/working/cikti", exist_ok=True)
rapor = []
for i in s["istekler"]:
    t = time.time(); dosyalar = []
    try:
        for n in range(1, i.get("adet", 3) + 1):
            out = f"/tmp/out/{i['ad']}-{n}"
            calis(py, "demo.py", "--prompt", i["tarif"], "--duration", str(i.get("sure", 3)), "--seed", str(int(time.time()) % 100000 + n),
                  "--output", out, "--full_precision", cwd="/tmp/mm")
            flac = glob.glob(out + "/*.flac")[0]
            ad = f"{i['ad']}-{n}.wav"
            calis(py, "-c", f"import soundfile as sf; d, r = sf.read({flac!r}); sf.write({'/kaggle/working/cikti/' + ad!r}, d, r)")
            dosyalar.append(ad)
        rapor.append({"ad": i["ad"], "tarif": i["tarif"], "dosyalar": dosyalar})
    except Exception as e:
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
    print(i["ad"], int(time.time() - t), "sn", flush=True)
json.dump(rapor, open("/kaggle/working/cikti/rapor.json", "w"), ensure_ascii=False, indent=1)
print("toplam", int(time.time() - t0), "sn")
