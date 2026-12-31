# Kaggle isi: VoxCPM2 (Apache-2.0; ses tarifinden yeni ses ya da ornekten klon) veya Ahenk (VoxCPM2 + Turkce LoRA,
# CC-BY-4.0, tek yapay kadin sesi, duygulu) ile Turkce seslendirme. Siparisi uret.py doldurur.
import json, os, subprocess, sys, time
SIPARIS = __SIPARIS__
t0 = time.time()
def calis(*k, **kw):
    print("$", " ".join(k), flush=True); subprocess.run(k, check=True, **kw)
calis(sys.executable, "-m", "pip", "install", "-q", "uv")
calis("uv", "venv", "-q", "-p", "3.11", "/tmp/v")
calis("uv", "pip", "install", "-q", "-p", "/tmp/v/bin/python", "soundfile", "scipy",
      "voxcpm @ git+https://github.com/OpenBMB/VoxCPM@f0c787f0937dc1c9a8f4f64d9a332d9c5da2e629",
      "trnorm @ git+https://github.com/ozguradmin/ahenk-turkish-tts@a27c48e")
print("kurulum", int(time.time() - t0), "sn", flush=True)
open("/tmp/siparis.json", "w").write(SIPARIS)
open("/tmp/ic.py", "w").write(r'''
import base64, json, os, re, shutil, sys, tempfile, time
import soundfile as sf
from huggingface_hub import snapshot_download
from trnorm import normalize
from voxcpm import VoxCPM
s = json.load(open("/tmp/siparis.json"))
os.makedirs("/kaggle/working/cikti", exist_ok=True); rapor = []
modeller = {}

def model(motor):
    if motor not in modeller:
        modeller.clear()
        if motor == "ahenk":
            from voxcpm.model.voxcpm import LoRAConfig
            d = snapshot_download("ozgurguler/ahenk-tts-tr", revision="47ca55a", allow_patterns=["lora_*", "*.py", "instructions_tr.json"])
            sys.path.insert(0, d)
            cfg = json.load(open(os.path.join(d, "lora_config.json"), encoding="utf-8"))["lora_config"]
            modeller[motor] = VoxCPM.from_pretrained("openbmb/VoxCPM2", load_denoiser=False, optimize=False,
                                                     lora_config=LoRAConfig(**cfg), lora_weights_path=d)
        else:
            modeller[motor] = VoxCPM.from_pretrained("openbmb/VoxCPM2", load_denoiser=False)
    return modeller[motor]

def ayir(satir):
    """'(talimat)metin' -> (talimat, okunacak metin, sayilar yaziya cevrilmis)."""
    m = re.match(r"\s*\(([^)]*)\)\s*(.*)", satir)
    talimat, metin = (m.group(1), m.group(2)) if m else ("", satir)
    return talimat, normalize(metin)

for i in s["istekler"]:
    t = time.time(); dosyalar = []; geciciler = []
    try:
        motor = i.get("motor", "voxcpm"); m = model(motor); sr = m.tts_model.sample_rate
        ref = None; ref_metin = None
        if i.get("ornek"):
            fd, ref = tempfile.mkstemp(prefix="minus_ornek_", suffix=".wav")
            geciciler.append(ref)
            with os.fdopen(fd, "wb") as rf:
                rf.write(base64.b64decode(i["ornek"]))
        for n, satir in enumerate(i["satirlar"], 1):
            talimat, metin = ayir(satir)
            if motor == "ahenk":
                from instruction_pick import compose, pick
                from pause_clean import clean
                ins, mt, _ = pick(talimat or i.get("duygu", ""), metin, "auto")
                wav = clean(m.generate(text=compose(ins, mt), cfg_value=2.0, inference_timesteps=16, normalize=False), sr)[0]
            elif ref is None:
                tarif = ", ".join(x for x in (i.get("ses"), talimat) if x)
                wav = m.generate(text=(f"({tarif})" if tarif else "") + metin, cfg_value=2.0, inference_timesteps=10)
            elif ref_metin and not talimat:
                wav = m.generate(text=metin, prompt_wav_path=ref, prompt_text=ref_metin, reference_wav_path=ref,
                                 cfg_value=2.0, inference_timesteps=10)
            else:
                wav = m.generate(text=(f"({talimat})" if talimat else "") + metin, reference_wav_path=ref,
                                 cfg_value=2.0, inference_timesteps=10)
            ad = f"{i['ad']}-{n:02d}.wav"; sf.write(f"/kaggle/working/cikti/{ad}", wav, sr); dosyalar.append(ad)
            if motor != "ahenk" and ref is None:
                # Tariften tasarlanan ses ilk satirda sabitlenir; sonraki satirlar ondan klonlanir.
                fd_r, ref = tempfile.mkstemp(prefix="minus_ref_", suffix=".wav")
                os.close(fd_r)
                geciciler.append(ref)
                shutil.copy(f"/kaggle/working/cikti/{ad}", ref); ref_metin = metin
                shutil.copy(ref, f"/kaggle/working/cikti/{i['ad']}-ses.wav"); dosyalar.append(f"{i['ad']}-ses.wav")
        tarif = f"[{motor}{', ses: ' + i['ses'] if i.get('ses') else ''}] " + " | ".join(i["satirlar"])
        rapor.append({"ad": i["ad"], "tarif": tarif[:300], "dosyalar": dosyalar})
    except Exception as e:
        import traceback; traceback.print_exc()
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
    finally:
        for gp in geciciler:
            try:
                os.remove(gp)
            except OSError:
                pass
    print(i["ad"], int(time.time() - t), "sn", flush=True)
json.dump(rapor, open("/kaggle/working/cikti/rapor.json", "w"), ensure_ascii=False, indent=1)
''')
calis("/tmp/v/bin/python", "/tmp/ic.py")
print("toplam", int(time.time() - t0), "sn")
