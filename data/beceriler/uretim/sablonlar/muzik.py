# Kaggle isi: ACE-Step 1.5 (MIT) ile enstrumantal muzik. Siparisi uret.py doldurur.
import json, os, subprocess, sys, time
SIPARIS = json.loads(__SIPARIS__)
KOMIT = "ca1e85fe9430179831e6bc6be790c332190a3866"
t0 = time.time()
def calis(*k, **kw):
    print("$", " ".join(k), flush=True); subprocess.run(k, check=True, **kw)
calis(sys.executable, "-m", "pip", "install", "-q", "uv")
calis("git", "clone", "-q", "https://github.com/ace-step/ACE-Step-1.5", "/tmp/ace")
calis("git", "-C", "/tmp/ace", "checkout", "-q", KOMIT)
calis("uv", "sync", "-q", cwd="/tmp/ace")
print("kurulum", int(time.time() - t0), "sn", flush=True)
open("/tmp/ace/siparis.json", "w").write(json.dumps(SIPARIS))
open("/tmp/ace/uret_ic.py", "w").write(r'''
import json, os, shutil, time
from acestep.handler import AceStepHandler
from acestep.llm_inference import LLMHandler
from acestep.inference import GenerationParams, GenerationConfig, generate_music
s = json.load(open("siparis.json")); kok = os.getcwd(); ck = os.path.join(kok, "checkpoints")
from huggingface_hub import snapshot_download
snapshot_download("ACE-Step/Ace-Step1.5", local_dir=ck)
dit = AceStepHandler(); dit.initialize_service(project_root=kok, config_path="acestep-v15-turbo", device="cuda")
lm = LLMHandler(); lm.initialize(checkpoint_dir=ck, lm_model_path="acestep-5Hz-lm-1.7B", backend="pt", device="cuda")
os.makedirs("/kaggle/working/cikti", exist_ok=True); rapor = []
for i in s["istekler"]:
    t = time.time()
    try:
        p = GenerationParams(caption=i["tarif"], instrumental=True, duration=i.get("sure", 60), shift=3.0)
        c = GenerationConfig(batch_size=i.get("adet", 1), audio_format="mp3")
        r = generate_music(dit, lm, p, c, save_dir="/tmp/out")
        if not r.success:
            rapor.append({"ad": i["ad"], "hata": str(r.error)[:500]})
            continue
        dosyalar = []
        for n, a in enumerate(r.audios, 1):
            hedef = f"/kaggle/working/cikti/{i['ad']}-{n}.mp3"; shutil.copy(a["path"], hedef); dosyalar.append(os.path.basename(hedef))
        rapor.append({"ad": i["ad"], "tarif": i["tarif"], "dosyalar": dosyalar})
        print(i["ad"], "uretildi", int(time.time() - t), "sn", flush=True)
    except Exception as e:
        rapor.append({"ad": i["ad"], "hata": repr(e)[:500]})
        print(i["ad"], "HATA", repr(e)[:200], flush=True)
with open("/kaggle/working/cikti/rapor.json", "w") as _rf:
    json.dump(rapor, _rf, ensure_ascii=False, indent=1)
''')
calis("uv", "run", "python", "uret_ic.py", cwd="/tmp/ace")
print("toplam", int(time.time() - t0), "sn")
