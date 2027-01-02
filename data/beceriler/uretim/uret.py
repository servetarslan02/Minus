"""Kaggle'in ucretsiz GPU'sunda oyun icerigi uretir (muzik, gorsel, ses, seslendirme, 3B model, iskelet, hareket, video).

  python uret.py muzik "calm forest exploration, flute, loopable" --ad orman --sure 60 --adet 2 --hedef DIZIN
  python uret.py gorsel "low poly goblin warrior, front view, white background" --ad goblin --adet 2 --hedef DIZIN [--seffaf] [--boyut 1024x1024]
  python uret.py ses "sword hitting a metal shield" --ad kilic-kalkan --sure 2 --adet 3 --hedef DIZIN [--dongu] [--motor kaggle]
    (once ElevenLabs: saniyeler surer; uc hesap, ayda ~480 adet 3 sn'lik efekt; krediler bitince kalanlar Kaggle'da.
     --dongu: kesintisiz donen ortam sesi, yalniz ElevenLabs)
  python uret.py seslendirme --metin satirlar.txt --ad koylu --ses "elderly man, deep warm raspy voice" --hedef DIZIN [--ornek koylu-ses.wav]
  python uret.py seslendirme --metin satirlar.txt --ad anlatici --motor ahenk [--duygu calm] --hedef DIZIN
  python uret.py seslendirme --metin satirlar.txt --ad gardiyan --ses Harry [--model eleven_v3] --hedef DIZIN
    (motor SESLER.md'den: kayitli karakter kendi sesiyle; yeni karakter once ElevenLabs hazir sesi, ulasilamazsa Kaggle)
  python uret.py sesdonustur kayit.wav --ad gardiyan-01 --ses Harry --hedef DIZIN   (ElevenLabs ses degistirici)
  python uret.py model3d gorsel.png --ad goblin --hedef DIZIN [--dokusuz]
  python uret.py iskelet model.glb --ad goblin --hedef DIZIN [--genel]
  python uret.py hareket "a person swings a sword from low to high, then steps back" --ad kilic-savurma --sure 3 --adet 2 --hedef DIZIN
    (klip ayakta baslamazsa baska tohumla yeniden denenir; yerde/oturarak baslamasi gereken klipte --yerden ver)
  python uret.py video "slow camera push toward a ruined castle at dusk" --ad acilis --sure 5 --hedef DIZIN [--gorsel ilk-kare.png] [--boyut 832x480]
  python uret.py kota
  python uret.py devam gorsel    (bekleme yarida kaldiysa: Kaggle'daki isin bitmesini bekler, ciktiyi ayni hedefe indirir)

Is gonderilir, bitene kadar beklenir (5-25 dk), ciktilar hedefe iner ve KAYNAKLAR.md'ye yazilir.
Anahtarlar: KAGGLE_API_TOKEN, ELEVENLABS_API_KEY, ELEVENLABS_API_KEY_2, ELEVENLABS_API_KEY_3 (yedekler) (Windows kullanici ortami).
"""
import base64
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
import urllib.error
import urllib.request
import wave
from datetime import date

KLASOR = os.path.dirname(os.path.abspath(__file__))
# Kaggle'a gonderilip ciktisi henuz inmemis isler; Minus acilista ve arayuzde okur
BEKLEYEN = os.path.join(os.path.dirname(os.path.dirname(KLASOR)), "veri", "uretim-bekleyen")
_MINUS_KAGGLE = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(KLASOR))), "tools", "kaggle-venv", "Scripts", "kaggle.cmd")
KAGGLE = _MINUS_KAGGLE if os.path.isfile(_MINUS_KAGGLE) else (shutil.which("kaggle") or "kaggle")
TURLER = {
    "muzik": {"sablon": "muzik.py", "lisans": "ACE-Step 1.5 (MIT); cikti kullaniciya aittir"},
    "gorsel": {"sablon": "gorsel.py", "lisans": "Z-Image-Turbo (Apache-2.0); cikti kullaniciya aittir"},
    "seslendirme": {"sablon": "seslendirme.py", "lisans": "VoxCPM2 (Apache-2.0); [ahenk] ise Ahenk LoRA (CC-BY-4.0, atif: ozgurguler/ahenk-tts-tr, yapay ses oldugu belirtilmeli); cikti kullaniciya aittir"},
    "ses": {"sablon": "ses.py", "lisans": "MMAudio agirliklari CC-BY-NC 4.0 (yalnizca ticari olmayan kullanim)"},
    "model3d": {"sablon": "model3d.py", "lisans": "Hunyuan3D-2 Community License (AB, Ingiltere, G.Kore disinda; aylik 1M kullanici altinda ticari serbest); cikti kullaniciya aittir"},
    "iskelet": {"sablon": "iskelet.py", "lisans": "UniRig (MIT); cikti kullaniciya aittir"},
    "hareket": {"sablon": "hareket.py", "lisans": "HY-Motion 1.0 Community License (AB, Ingiltere, G.Kore disinda); cikti kullaniciya aittir"},
    "video": {"sablon": "video.py", "lisans": "Wan2.2-TI2V-5B (Apache-2.0); cikti kullaniciya aittir"},
}


def hata(m):
    print("HATA:", m)
    sys.exit(1)


def ortam():
    e = dict(os.environ)
    if not e.get("KAGGLE_API_TOKEN"):
        try:
            import winreg
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment") as k:
                e["KAGGLE_API_TOKEN"] = winreg.QueryValueEx(k, "KAGGLE_API_TOKEN")[0]
        except (OSError, ImportError):
            hata("KAGGLE_API_TOKEN tanimli degil")
    e["PYTHONIOENCODING"] = "utf-8"
    return e


def kaggle(*a, timeout=300):
    try:
        r = subprocess.run(
            [KAGGLE, *a],
            capture_output=True,
            text=True,
            env=ortam(),
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
        )
        return r.returncode, (r.stdout + r.stderr).strip()
    except subprocess.TimeoutExpired:
        return 124, "Kaggle komutu zaman asimina ugradi"


def kullanici():
    _, c = kaggle("config", "view")
    for s in c.splitlines():
        if "username:" in s:
            return s.split(":", 1)[1].strip()
    hata("Kaggle kullanici adi okunamadi: " + c[-300:])


def secenek(args, ad, varsayilan=None):
    if ad not in args:
        return varsayilan
    idx = args.index(ad)
    if idx + 1 >= len(args):
        hata(f"{ad} secenegi icin deger gerekli")
    return args[idx + 1]


AD_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")


def dogrula_ad(ad):
    if not ad or not AD_RE.match(ad):
        hata(f"Gecersiz --ad '{ad}' (yalnizca [A-Za-z0-9_-], 1-64 karakter)")
    return ad


def bos_ad(hedef, dosya):
    """Eski ciktinin ustune yazma (begenilen dosya kaybolmasin): varsa goblin_2.glb, goblin_3.glb..."""
    kok, uz = os.path.splitext(dosya)
    ad, n = dosya, 2
    while os.path.exists(os.path.join(hedef, ad)):
        ad, n = f"{kok}_{n}{uz}", n + 1
    return ad


def sira_kilidi(tur):
    """Ayni turden isler ayni Kaggle defterini (minus-<tur>) kullanir; ust uste binmesinler diye sirayla calisir.
    Kilit surec bitince (cokse bile) isletim sistemince birakilir."""
    f = open(os.path.join(tempfile.gettempdir(), f"minus-kaggle-{tur}.kilit"), "a+")
    try:
        import msvcrt
        kilitle = lambda: msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
    except ImportError:
        try:
            import fcntl
            kilitle = lambda: fcntl.flock(f.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except ImportError:
            return f
    bekledi = False
    while True:
        try:
            f.seek(0)
            kilitle()
            return f
        except OSError:
            if not bekledi:
                print(f"Baska bir '{tur}' isi suruyor; o bitince baslanacak...", flush=True)
                bekledi = True
            time.sleep(30)


# Kaggle betik boyutu ~1 MB ile sinirli (olculdu: 0,9 MB gecer, 1,5 MB "400 Bad Request").
KOD_SINIRI = 900 * 1024
# Buyuk girdiler ozel veri setinden okunur; bu on ek dosyalari base64 olarak siparise geri koyar (sablonlar degismez).
ON_EK = '''import base64 as _b64, glob as _glob, json as _json, time as _time
def _siparis_coz(s):
    d = _json.loads(s)
    for i in d["istekler"]:
        for k, v in list(i.items()):
            if isinstance(v, dict) and "_dosya" in v:
                for _ in range(60):
                    yol = _glob.glob("/kaggle/input/**/" + v["_dosya"], recursive=True)
                    if yol: break
                    _time.sleep(10)
                else:
                    raise SystemExit("girdi dosyasi veri setinde yok: " + v["_dosya"])
                with open(yol[0], "rb") as _bf:
                    i[k] = _b64.b64encode(_bf.read()).decode()
    return _json.dumps(d)
'''


def veri_seti_yukle(kul, tur, siparis):
    """Siparisteki base64 alanlari dosyaya yazar, ozel veri setine (minus-girdi-<tur>) yeni surum olarak yukler."""
    slug = f"minus-girdi-{tur}"
    d = tempfile.mkdtemp(prefix="kg-girdi-")
    damga = time.strftime("%Y%m%d%H%M%S")
    for n, i in enumerate(siparis["istekler"]):
        for k in ("model", "gorsel", "ornek"):
            if isinstance(i.get(k), str) and len(i[k]) > 1000:
                ad = f"{damga}-{n}-{k}.bin"
                with open(os.path.join(d, ad), "wb") as bf:
                    bf.write(base64.b64decode(i[k]))
                i[k] = {"_dosya": ad}
    with open(os.path.join(d, "dataset-metadata.json"), "w", encoding="utf-8") as mf:
        json.dump({"title": slug, "id": f"{kul}/{slug}", "licenses": [{"name": "CC0-1.0"}]}, mf)
    var, _ = kaggle("datasets", "status", f"{kul}/{slug}")
    k, c = kaggle("datasets", "version", "-p", d, "-m", damga) if var == 0 else kaggle("datasets", "create", "-p", d)
    shutil.rmtree(d, ignore_errors=True)
    if k:
        hata("girdi veri seti yuklenemedi: " + c[-400:])
    for _ in range(60):
        _, s = kaggle("datasets", "status", f"{kul}/{slug}")
        if "ready" in s.lower():
            break
        time.sleep(10)
    print("girdi veri setine yuklendi:", slug, flush=True)
    return f"{kul}/{slug}"


def gonder_bekle(tur, siparis, hedef):
    kilit = sira_kilidi(tur)  # noqa: F841 (surec boyunca acik kalmali)
    kul = kullanici()
    kimlik = f"{kul}/minus-{tur}"
    is_dizin = tempfile.mkdtemp(prefix="kg-")
    with open(os.path.join(KLASOR, "sablonlar", TURLER[tur]["sablon"]), encoding="utf-8") as sf:
        sablon = sf.read()
    kod = sablon.replace("__SIPARIS__", repr(json.dumps(siparis, ensure_ascii=False)))
    veri = []
    if len(kod.encode("utf-8")) > KOD_SINIRI:
        veri = [veri_seti_yukle(kul, tur, siparis)]
        kod = ON_EK + sablon.replace("__SIPARIS__", "_siparis_coz(" + repr(json.dumps(siparis, ensure_ascii=False)) + ")")
        if len(kod.encode("utf-8")) > KOD_SINIRI:
            hata("siparis cok buyuk (metin cok uzun); isi bolun")
    with open(os.path.join(is_dizin, "is.py"), "w", encoding="utf-8") as kf:
        kf.write(kod)
    with open(os.path.join(is_dizin, "kernel-metadata.json"), "w", encoding="utf-8") as kmf:
        json.dump({"id": kimlik, "title": f"minus-{tur}", "code_file": "is.py", "language": "python",
                   "kernel_type": "script", "is_private": True, "enable_gpu": True, "enable_internet": True,
                   "machine_shape": "NvidiaTeslaT4", "dataset_sources": veri, "competition_sources": [], "kernel_sources": []}, kmf)
    t_sira = time.time()
    while True:
        k, c = kaggle("kernels", "push", "-p", is_dizin)
        if "session count" not in c or time.time() - t_sira > 3 * 3600:
            break
        print("Kaggle'da 2 GPU isi zaten calisiyor; sira bekleniyor...", flush=True)
        time.sleep(60)
    if k or "successfully" not in c.lower():
        hata("gonderilemedi: " + c[-400:])
    print("gonderildi:", kimlik, flush=True)
    os.makedirs(BEKLEYEN, exist_ok=True)
    with open(os.path.join(BEKLEYEN, tur + ".json"), "w", encoding="utf-8") as bf:
        json.dump({"kimlik": kimlik, "hedef": hedef, "komut": sys.argv[1:], "zaman": time.time(),
                   "session_id": os.environ.get("MINUS_SESSION_ID", "")}, bf, ensure_ascii=False)
    bekle_indir(kimlik, tur, hedef)
    shutil.rmtree(is_dizin, ignore_errors=True)


def kayit_sil(tur):
    try:
        os.remove(os.path.join(BEKLEYEN, tur + ".json"))
    except OSError:
        pass


def bekle_indir(kimlik, tur, hedef):
    """Kaggle isi bitene kadar bekler, ciktiyi hedefe indirir. Minus yeniden baslayip bekleyen surec olunce
    `devam` ayni isi yeniden gondermeden buradan surdurur (Kaggle'daki is calismaya devam eder)."""
    t0 = time.time()
    time.sleep(30)
    while True:
        k, d = kaggle("kernels", "status", kimlik)
        # Sorgunun kendisi basarisizsa (ag, kimlik) is bitmis sayilmaz; kaydi silinmemeli.
        if k == 0 and any(s in d for s in ("COMPLETE", "ERROR", "CANCEL")):
            break
        if time.time() - t0 > 3 * 3600:
            hata("3 saatte bitmedi: " + d)
        time.sleep(30)
    print("bitti:", d.split("status")[-1].strip(), int(time.time() - t0), "sn", flush=True)
    cikis = tempfile.mkdtemp(prefix="kg-cikti-")
    # Video ciktilari yavas baglantida dakikalarca iner.
    k, c = kaggle("kernels", "output", kimlik, "-p", cikis, timeout=1700)
    if k and "COMPLETE" in d:
        hata(f"cikti indirilemedi ({c[-300:]}); `uret.py devam {tur}` ile yeniden dene")
    rapor_yol = os.path.join(cikis, "cikti", "rapor.json")
    if "COMPLETE" not in d or not os.path.exists(rapor_yol):
        if "COMPLETE" not in d:
            kayit_sil(tur)  # is olmus; yeniden denemek anlamsiz
        gunluk = glob.glob(os.path.join(cikis, "*.log"))
        son = ""
        if gunluk:
            try:
                with open(gunluk[0], encoding="utf-8") as gf:
                    son = "".join(x.get("data", "") for x in json.load(gf))[-1500:]
            except (ValueError, OSError):
                with open(gunluk[0], encoding="utf-8", errors="replace") as gf:
                    son = gf.read()[-1500:]
        hata("uretim basarisiz. Kaggle gunlugunun sonu:\n" + son)
    with open(rapor_yol, encoding="utf-8") as rf:
        rapor = json.load(rf)
    for r in rapor:
        if "hata" in r:
            print("HATA", r["ad"], r["hata"])
    rapor = [r for r in rapor if "hata" not in r]
    for r in rapor:
        if "bukme" in r:
            print("bukme testi", r["ad"], r["bukme"])
        if "uyari" in r:
            print("UYARI", r["ad"], r["uyari"])
        for d, p in r.get("poz", {}).items():
            print("poz", d, p)
            if "uyari" in p:
                print("UYARI", d, p["uyari"])
    if not rapor:
        hata("hicbir cikti uretilemedi")
    os.makedirs(hedef, exist_ok=True)
    cikti_kok = os.path.realpath(os.path.join(cikis, "cikti"))
    hedef_kok = os.path.realpath(hedef)
    yeni = not os.path.exists(os.path.join(hedef, "KAYNAKLAR.md"))
    with open(os.path.join(hedef, "KAYNAKLAR.md"), "a", encoding="utf-8") as f:
        if yeni:
            f.write("# Kaynaklar ve lisanslar\n\n")
        for r in rapor:
            adlar = []
            for dosya in r["dosyalar"]:
                temiz_dosya = os.path.basename(dosya)
                kaynak_yol = os.path.realpath(os.path.join(cikti_kok, temiz_dosya))
                if os.path.commonpath([cikti_kok, kaynak_yol]) != cikti_kok or not os.path.isfile(kaynak_yol):
                    raise ValueError(f"Gecersiz cikti dosya yolu: {dosya}")
                ad = bos_ad(hedef, temiz_dosya)
                hedef_yol = os.path.realpath(os.path.join(hedef_kok, ad))
                if os.path.commonpath([hedef_kok, hedef_yol]) != hedef_kok:
                    raise ValueError(f"Gecersiz hedef dosya yolu: {ad}")
                shutil.copy(kaynak_yol, hedef_yol)
                adlar.append(ad)
                print("indi:", os.path.join(hedef, ad))
            f.write(f"- {', '.join(adlar)} (Minus uretimi, Kaggle) - tarif: {r.get('tarif', '')} - "
                    f"model lisansi: {TURLER[tur]['lisans']} - uretildi {date.today()}\n")
    shutil.rmtree(cikis, ignore_errors=True)
    kayit_sil(tur)  # dosyalar hedefte; yarida kalirsa `devam` yeniden indirebilsin


ELEVEN_ANAHTARLAR = ("ELEVENLABS_API_KEY", "ELEVENLABS_API_KEY_2", "ELEVENLABS_API_KEY_3")  # sirayla; biri tukenince digeri
ELEVEN_LISANS = "ElevenLabs ucretsiz plan, ticari kullanim yok, atif: elevenlabs.io (ucretli planda ticari serbest)"
_eleven_tukenen = set()


def _ortam_degeri(ad):
    if os.environ.get(ad):
        return os.environ[ad]
    try:  # Minus anahtar eklenmeden once acildiysa ortaminda yoktur
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment") as k:
            return winreg.QueryValueEx(k, ad)[0]
    except OSError:
        return None


def eleven(yol, govde=None, ses_dosyasi=None, form=None):
    """ElevenLabs istegi; anahtarlari sirayla dener. Hepsi tukendi/yok/erisilemedi ise None (cagiran Kaggle'a gecer)."""
    for ad in ELEVEN_ANAHTARLAR:
        anahtar = _ortam_degeri(ad)
        if not anahtar or ad in _eleven_tukenen:
            continue
        h = {"xi-api-key": anahtar}
        if ses_dosyasi:
            sinir = uuid.uuid4().hex
            temizle = lambda s: re.sub(r'[\r\n"]+', "_", str(s))
            veri = b"".join(f'--{sinir}\r\nContent-Disposition: form-data; name="{temizle(k)}"\r\n\r\n{v}\r\n'.encode()
                            for k, v in (form or {}).items())
            dosya_adi = temizle(os.path.basename(ses_dosyasi))
            veri += (f'--{sinir}\r\nContent-Disposition: form-data; name="audio"; filename="{dosya_adi}"'
                     f"\r\nContent-Type: application/octet-stream\r\n\r\n").encode()
            with open(ses_dosyasi, "rb") as sf:
                veri += sf.read()
            veri += f"\r\n--{sinir}--\r\n".encode()
            h["Content-Type"] = f"multipart/form-data; boundary={sinir}"
        else:
            veri = json.dumps(govde).encode()
            h["Content-Type"] = "application/json"
        try:
            with urllib.request.urlopen(urllib.request.Request("https://api.elevenlabs.io/v1/" + yol, data=veri, headers=h),
                                        timeout=180) as y:
                return y.read()
        except urllib.error.HTTPError as e:
            neden = e.read()[:300].decode(errors="replace")
            if e.code not in (401, 402, 403, 429) and e.code < 500:  # 5xx gecici: Kaggle'a dus, isi oldurme
                hata(f"ElevenLabs {e.code}: {neden}")
            print(f"ElevenLabs {ad} kullanilamiyor ({e.code}: {neden})")
            if e.code in (401, 429) or "quota" in neden or "unusual_activity" in neden:
                _eleven_tukenen.add(ad)  # bu hesaba ozgu: siradaki anahtari dene
                continue
            return None  # ucretli plan isteyen ozellik: diger hesap da ucretsiz, denemeye gerek yok
        except (urllib.error.URLError, TimeoutError) as e:
            print(f"ElevenLabs'a ulasilamadi ({e})")
            return None
    return None


def eleven_ses_kimligi(ad):
    """Hazir ses adindan (Bill, Harry...) kimlik. Ucretsiz planda yalnizca hesabin hazir sesleri API'de kullanilir."""
    veri = None
    for anahtar_adi in ELEVEN_ANAHTARLAR:
        anahtar = _ortam_degeri(anahtar_adi)
        if anahtar:
            try:
                with urllib.request.urlopen(urllib.request.Request("https://api.elevenlabs.io/v1/voices",
                                                                   headers={"xi-api-key": anahtar}), timeout=30) as y:
                    veri = json.load(y)["voices"]
                break
            except (urllib.error.URLError, TimeoutError, ValueError, KeyError):
                continue
    if veri is None:
        return None
    for v in veri:
        if v["name"].split(" - ")[0].strip().lower() == ad.lower() or v["voice_id"] == ad:
            return v["voice_id"]
    hata(f"'{ad}' sesi yok. Secenekler: " + "; ".join(v["name"] for v in veri))


def wav_yaz(yol, pcm, kanal, hiz=44100):
    with wave.open(yol, "wb") as w:  # ElevenLabs ham PCM: 16 bit (efektte ucretsiz planda 44.1 kHz stereo veriliyor)
        w.setnchannels(kanal)
        w.setsampwidth(2)
        w.setframerate(hiz)
        w.writeframes(pcm)


def kaynak_yaz(hedef, adlar, tarif, lisans=ELEVEN_LISANS):
    yeni = not os.path.exists(os.path.join(hedef, "KAYNAKLAR.md"))
    with open(os.path.join(hedef, "KAYNAKLAR.md"), "a", encoding="utf-8") as f:
        if yeni:
            f.write("# Kaynaklar ve lisanslar\n\n")
        f.write(f"- {', '.join(adlar)} (Minus uretimi, ElevenLabs) - tarif: {tarif} - lisans: {lisans} - uretildi {date.today()}\n")


def eleven_ses(ad, tarif, sure, adet, hedef, dongu=False):
    """Ses efekti (saniyesi ~20 kredi). Uretilen dosya sayisini dondurur; ElevenLabs bitince kalanlari Kaggle uretir."""
    if not 0.5 <= sure <= 30:
        hata("--sure 0.5-30 sn olmali (ElevenLabs siniri)")
    os.makedirs(hedef, exist_ok=True)
    govde = {"text": tarif, "duration_seconds": sure}
    if dongu:
        govde.update(loop=True, model_id="eleven_text_to_sound_v2")
    adlar = []
    for _ in range(adet):
        pcm = eleven("sound-generation?output_format=pcm_44100", govde)
        if pcm is None:
            print("ElevenLabs kullanilamadi, kalanlar Kaggle'a geciyor")
            break
        ad_ = bos_ad(hedef, f"{ad}-{len(adlar) + 1}.wav")
        wav_yaz(os.path.join(hedef, ad_), pcm, 2)
        adlar.append(ad_)
        print("indi:", os.path.join(hedef, ad_))
    if adlar:
        kaynak_yaz(hedef, adlar, tarif + (" (dongu)" if dongu else ""))
    return len(adlar)


# Hazir seslerin VoxCPM2 karsiligi: yeni karakter ElevenLabs'a hic ulasamazsa Kaggle'da buna en yakin sesle uretilir.
HAZIR_SES_TARIF = {
    "roger": "Middle-aged man, laid-back, casual, resonant voice", "sarah": "Young woman, mature, reassuring, confident voice",
    "laura": "Young woman, enthusiastic, quirky, sassy voice", "charlie": "Young man, deep, confident, energetic voice",
    "george": "Middle-aged man, warm, captivating storyteller voice", "callum": "Middle-aged man, husky, gravelly trickster voice",
    "river": "Middle-aged neutral voice, relaxed and calm", "harry": "Young man, rough, fierce warrior voice, loud",
    "liam": "Young man, energetic and warm voice", "alice": "Middle-aged woman, clear, engaging, friendly voice",
    "matilda": "Middle-aged woman, professional, pleasing alto voice", "will": "Young man, relaxed, laid-back, optimistic voice",
    "jessica": "Young woman, playful, bright, warm voice", "eric": "Man in his forties, smooth, trustworthy tenor voice",
    "bella": "Middle-aged woman, professional, bright, warm voice", "chris": "Middle-aged man, charming, natural voice",
    "brian": "Middle-aged man, deep, resonant, comforting voice", "daniel": "Middle-aged man, strong, steady broadcaster voice",
    "lily": "Middle-aged woman, velvety, warm actress voice", "adam": "Middle-aged man, dominant, firm, brash tenor voice",
    "bill": "Old man, wise, mature, friendly and comforting voice",
}


def _b64_dosya(yol):
    with open(yol, "rb") as bf:
        return base64.b64encode(bf.read()).decode()


def sesler_kaydi(hedef):
    """SESLER.md: karakter -> ses dosyasi ya da eleven:<hazir ses>."""
    try:
        with open(os.path.join(hedef, "SESLER.md"), encoding="utf-8") as sf:
            satirlar = sf.read().splitlines()
    except OSError:
        return {}
    kayit = {}
    for x in satirlar:
        h = [c.strip() for c in x.strip().strip("|").split("|")]
        if len(h) >= 3 and h[0] and not h[0].startswith("-") and h[0].lower() != "karakter":
            kayit[h[0]] = h[2]
    return kayit


def eleven_seslendirme(ad, satirlar, ses, model, hedef, yeni):
    """Turkce replikler, hesabin hazir sesiyle. Hic replik inmeden ElevenLabs kullanilamazsa ve karakter yeniyse False
    doner (cagiran Kaggle'a gecer); kayitli ElevenLabs karakterinde Kaggle'a gecilmez, ses degisirdi."""
    kimlik = eleven_ses_kimligi(ses)
    if kimlik is None:
        if yeni:
            return False
        hata("ElevenLabs'a ulasilamadi ya da anahtar yok; kayitli ElevenLabs karakteri Kaggle'a gecemez")
    os.makedirs(hedef, exist_ok=True)
    adlar = []
    for n, metin in enumerate(satirlar, 1):
        metin = re.sub(r"^\(([^)]*)\)\s*", r"[\1] ", metin)  # VoxCPM talimati "(Angry tone.)" -> ses etiketi
        wav = eleven(f"text-to-speech/{kimlik}?output_format=wav_24000",  # ucretsiz planda en iyi WAV
                     {"text": metin, "model_id": model, "language_code": "tr"})
        if wav is None:
            if yeni and not adlar:
                return False
            hata(f"ElevenLabs kullanilamadi, sebep yukarida ({len(adlar)}/{len(satirlar)} replik indi). Kredi bittiyse ay "
                 "basinda yenilenir; Kaggle'a gecilmez cunku karakterin sesi degisir.")
        ad_ = bos_ad(hedef, f"{ad}-{n:02d}.wav")
        with open(os.path.join(hedef, ad_), "wb") as wf:
            wf.write(wav)
        adlar.append(ad_)
        print("indi:", os.path.join(hedef, ad_))
    kaynak_yaz(hedef, adlar, f"ses {ses}, model {model}")
    if yeni:
        print(f"YENI KARAKTER: kullanici begenirse SESLER.md'ye ekle: | {re.sub(r'-[0-9]+$', '', ad)} | ElevenLabs {ses} | eleven:{ses} |")
    return True


def eleven_donustur(kayit, ad, ses, hedef):
    """Ses degistirici: kullanicinin kendi okudugu replik, karakterin sesine cevrilir (vurgu/duygu korunur)."""
    if not os.path.isfile(kayit):
        hata("kayit yok: " + kayit)
    kimlik = eleven_ses_kimligi(ses) or hata("ElevenLabs'a ulasilamadi ya da anahtar yok")
    wav = eleven(f"speech-to-speech/{kimlik}?output_format=wav_24000", ses_dosyasi=kayit,
                 form={"model_id": "eleven_multilingual_sts_v2"})
    if wav is None:
        hata("ElevenLabs kullanilamadi, sebep yukarida; ses degistiricinin Kaggle karsiligi yok")
    os.makedirs(hedef, exist_ok=True)
    ad_ = bos_ad(hedef, f"{ad}.wav")
    with open(os.path.join(hedef, ad_), "wb") as wf:
        wf.write(wav)
    print("indi:", os.path.join(hedef, ad_))
    kaynak_yaz(hedef, [ad_], f"ses degistirici, kaynak kayit {os.path.basename(kayit)}, ses {ses}")


def _pozitif_int(deger, alan, mn=1, mx=100):
    try:
        v = int(deger)
    except (TypeError, ValueError):
        hata(f"{alan} gecerli tam sayi olmali: {deger!r}")
    if v < mn or v > mx:
        hata(f"{alan} {mn}..{mx} araliginda olmali (verilen: {v})")
    return v


def _pozitif_float(deger, alan, mn=0.5, mx=300.0):
    try:
        v = float(deger)
    except (TypeError, ValueError):
        hata(f"{alan} gecerli sayi olmali: {deger!r}")
    if v != v or v < mn or v > mx:
        hata(f"{alan} {mn}..{mx} araliginda olmali (verilen: {v})")
    return v


def _boyut_coz(deger, alan="--boyut"):
    parcalar = str(deger or "").lower().split("x")
    if len(parcalar) != 2:
        hata(f"{alan} GENISLIKxYUKSEKLIK biciminde olmali (ornek 1024x1024): {deger!r}")
    return _pozitif_int(parcalar[0], f"{alan} genislik", 64, 4096), _pozitif_int(parcalar[1], f"{alan} yukseklik", 64, 4096)


def main():
    a = sys.argv[1:]
    if not a or a[0] not in tuple(TURLER) + ("kota", "devam", "sesdonustur"):
        print(__doc__)
        sys.exit(1)
    if a[0] == "kota":
        k, c = kaggle("kernels", "list", "--mine", "--page-size", "5")
        print(c if not k else "HATA: " + c)
        print("Haftalik GPU kotasi: kaggle.com > Settings (API kalan sureyi vermiyor).")
        return
    if a[0] == "devam":
        if len(a) < 2 or a[1] not in TURLER:
            hata("devam TUR [--hedef DIZIN] (TUR: %s)" % ", ".join(TURLER))
        # Once kilit: ayni isi indiren surec varsa bitmesi beklenir, sonra kayda bakilir (iki kez inmesin).
        kilit = sira_kilidi(a[1])  # noqa: F841
        try:
            with open(os.path.join(BEKLEYEN, a[1] + ".json"), encoding="utf-8") as kf:
                kayit = json.load(kf)
        except (OSError, ValueError):
            kayit = {}
        hedef = secenek(a, "--hedef") or kayit.get("hedef")
        if not hedef:
            hata(f"bekleyen {a[1]} isi kaydi yok (cikti zaten indi ya da is hic gonderilmedi); --hedef ile zorla")
        bekle_indir(kayit.get("kimlik") or f"{kullanici()}/minus-{a[1]}", a[1], hedef)
        return
    hedef = secenek(a, "--hedef") or hata("--hedef DIZIN gerekli")
    ad = dogrula_ad(secenek(a, "--ad") or hata("--ad gerekli (dosya adi on eki, ascii)"))
    if a[0] != "seslendirme" and (len(a) < 2 or a[1].startswith("--")):
        hata("tarif/gorsel eksik")
    if a[0] == "sesdonustur":
        return eleven_donustur(a[1], ad, secenek(a, "--ses") or hata("--ses gerekli (hazir ses adi, ornek Harry)"), hedef)
    if a[0] == "muzik":
        siparis = {"istekler": [{"ad": ad, "tarif": a[1], "sure": _pozitif_int(secenek(a, "--sure", 60), "--sure", 5, 300),
                                 "adet": _pozitif_int(secenek(a, "--adet", 2), "--adet", 1, 16)}]}
    elif a[0] == "seslendirme":
        m = secenek(a, "--metin") or hata("--metin satirlar.txt gerekli (her satir bir replik)")
        with open(m, encoding="utf-8") as mf:
            satirlar = [x.strip() for x in mf if x.strip()]
        ornek, ses = secenek(a, "--ornek"), secenek(a, "--ses")
        karakter = re.sub(r"-[0-9]+$", "", ad)  # koylu-2 -> koylu
        kayit = sesler_kaydi(hedef).get(karakter, "")
        ornek_dosya = next((os.path.join(hedef, f) for f in (kayit, f"{karakter}-ses.wav", f"{ad}-ses.wav")
                            if f and f.endswith(".wav") and os.path.exists(os.path.join(hedef, f))), None)
        # Varsayilan: kayitli karakter kendi motoruyla (ses degismesin), yeni karakter once ElevenLabs
        motor = secenek(a, "--motor") or ("voxcpm" if ornek or ornek_dosya else "eleven")
        if motor not in ("voxcpm", "ahenk", "eleven"):
            hata("--motor voxcpm, ahenk ya da eleven olmali")
        if motor == "eleven":
            if kayit.startswith("eleven:"):
                ses = kayit.split(":", 1)[1]
            ses = ses or hata("--ses gerekli: yeni karakter icin hazir ses adi (Harry, Bill, Callum...)")
            if eleven_seslendirme(ad, satirlar, ses, secenek(a, "--model", "eleven_v3"), hedef,
                                  yeni=not kayit and not ornek_dosya):
                return
            print("UYARI: ElevenLabs kullanilamadi, yeni karakter Kaggle'da (VoxCPM2) uretiliyor; ses ElevenLabs'takinden "
                  "farkli olur. SESLER.md'ye bu karakteri -ses.wav dosyasiyla yaz.")
            motor, ses = "voxcpm", HAZIR_SES_TARIF.get(ses.lower(), ses)
            satirlar = [re.sub(r"^\[([^\]]*)\]\s*", lambda m: f"({m.group(1).capitalize()} tone.) ", x) for x in satirlar]
        if motor == "voxcpm" and not ornek and ornek_dosya:
            ornek = ornek_dosya
            print(f"'{karakter}' kayitli sesiyle uretiliyor: {ornek} (yeni ses istenirse once o -ses.wav'i sil)")
        siparis = {"istekler": [{"ad": ad, "satirlar": satirlar, "motor": motor, "ses": ses,
                                 "duygu": secenek(a, "--duygu", ""),
                                 "ornek": _b64_dosya(ornek) if ornek else None}]}
    elif a[0] == "ses":
        sure = _pozitif_float(secenek(a, "--sure", 3), "--sure", 0.5, 60.0)
        adet = _pozitif_int(secenek(a, "--adet", 3), "--adet", 1, 16)
        motor = secenek(a, "--motor", "eleven")
        if motor not in ("eleven", "kaggle"):
            hata("--motor eleven ya da kaggle olmali")
        if motor == "eleven":
            adet -= eleven_ses(ad, a[1], sure, adet, hedef, "--dongu" in a)
            if not adet:
                return
        siparis = {"istekler": [{"ad": ad, "tarif": a[1], "sure": sure, "adet": adet}]}
    elif a[0] == "gorsel":
        g, y = _boyut_coz(secenek(a, "--boyut", "1024x1024"))
        siparis = {"istekler": [{"ad": ad, "tarif": a[1], "adet": _pozitif_int(secenek(a, "--adet", 2), "--adet", 1, 16),
                                 "genislik": g, "yukseklik": y, "seffaf": "--seffaf" in a}]}
    elif a[0] == "hareket":
        siparis = {"istekler": [{"ad": ad, "tarif": a[1], "sure": _pozitif_float(secenek(a, "--sure", 3), "--sure", 0.5, 60.0),
                                 "adet": _pozitif_int(secenek(a, "--adet", 2), "--adet", 1, 16), "ayakta": "--yerden" not in a}]}
    elif a[0] == "video":
        g, y = _boyut_coz(secenek(a, "--boyut", "832x480"))
        ilk = secenek(a, "--gorsel")
        if ilk and not os.path.isfile(ilk):
            hata("gorsel yok: " + ilk)
        siparis = {"istekler": [{"ad": ad, "tarif": a[1], "sure": _pozitif_float(secenek(a, "--sure", 5), "--sure", 1.0, 60.0),
                                 "adet": _pozitif_int(secenek(a, "--adet", 1), "--adet", 1, 8), "genislik": g, "yukseklik": y,
                                 "gorsel": _b64_dosya(ilk) if ilk else None}]}
    elif a[0] == "iskelet":
        uz = os.path.splitext(a[1])[1].lower().lstrip(".")
        if not os.path.isfile(a[1]) or uz not in ("glb", "fbx", "obj"):
            hata("model yok ya da bicim desteklenmiyor (glb/fbx/obj; gltf ise once glb'ye cevir): " + a[1])
        siparis = {"istekler": [{"ad": ad, "tarif": os.path.basename(a[1]), "uzanti": uz, "insan": "--genel" not in a,
                                 "model": _b64_dosya(a[1])}]}
    else:
        if not os.path.isfile(a[1]):
            hata("gorsel yok: " + a[1])
        siparis = {"istekler": [{"ad": ad, "tarif": os.path.basename(a[1]), "doku": "--dokusuz" not in a,
                                 "gorsel": _b64_dosya(a[1])}]}
    gonder_bekle(a[0], siparis, hedef)


if __name__ == "__main__":
    main()
