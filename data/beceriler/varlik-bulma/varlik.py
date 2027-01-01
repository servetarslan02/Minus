"""Oyun varligi (3B model, doku, HDRI, ses) ara ve indir. Yalnizca standart kutuphane.

  python varlik.py ara polyhaven "crate" [--tur models|textures|hdris]
  python varlik.py ara ambientcg "brick"
  python varlik.py ara freesound "sword hit"
  python varlik.py ara sketchfab "low poly tree"
  python varlik.py ara opengameart "battle" [--tur muzik|ses|2d|3d|doku]
  python varlik.py indir opengameart <id> <hedef_klasor>
  python varlik.py ara itch "rigged character"
  python varlik.py indir itch <yazar/paket> <hedef_klasor>
  python varlik.py ara kenney "character"
  python varlik.py indir kenney <id> <hedef_klasor>
  python varlik.py indir polyhaven <id> <hedef_klasor> [--cozunurluk 1k]
  python varlik.py indir ambientcg <id> <hedef_klasor> [--cozunurluk 1K-JPG]
  python varlik.py indir freesound <id> <hedef_klasor>
  python varlik.py indir sketchfab <uid> <hedef_klasor>

Her indirme hedef klasorun KAYNAKLAR.md dosyasina kaynak + lisans satiri ekler.
Anahtarlar ortam degiskeninden (Windows kullanici degiskeni): FREESOUND_KEY, SKETCHFAB_TOKEN. Polyhaven ve ambientcg anahtarsiz.
"""
import html
import http.client
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from datetime import date

UA = {"User-Agent": "OyunStudyo-Minus/1.0"}


def anahtar(ad):
    k = os.environ.get(ad, "")
    if not k and os.name == "nt":
        try:
            import winreg

            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment") as h:
                k = winreg.QueryValueEx(h, ad)[0]
        except OSError:
            pass
    if not k:
        sys.exit(f"HATA: {ad} tanimli degil. Kullaniciya haber ver (hesaptan ucretsiz alinir); anahtari uydurma.")
    return k


def baglan(url, baslik=None, ac=None, veri=None):
    """Adresi acar; hata adres ve nedenle birlikte tek satir yazilir."""
    ist = urllib.request.Request(url, data=veri, headers={**UA, **(baslik or {})})
    try:
        return (ac.open if ac else urllib.request.urlopen)(ist, timeout=60)
    except urllib.error.HTTPError as e:
        sys.exit(f"HATA: {url.split('?')[0]} -> {e.code} {e.reason}")
    except OSError as e:
        sys.exit(f"HATA: {url.split('?')[0]} -> baglanti hatasi ({getattr(e, 'reason', e)})")


def getir(url, baslik=None, ham=False):
    try:
        with baglan(url, baslik) as r:
            veri = r.read()
        return veri if ham else json.loads(veri)
    except (OSError, http.client.HTTPException) as e:
        sys.exit(f"HATA: {url.split('?')[0]} -> baglanti koptu ({e})")
    except ValueError:
        sys.exit(f"HATA: {url.split('?')[0]} -> beklenmeyen cevap (JSON degil)")


EN_BUYUK_INDIRME = 2 * 1024 * 1024 * 1024


def kaydet(url, dosya, baslik=None, ac=None):
    """Parca parca indirir; dosya ancak tamami inince kendi adini alir, yarim ya da bos dosya kalmaz."""
    os.makedirs(os.path.dirname(dosya), exist_ok=True)
    gecici = dosya + ".indiriliyor"
    try:
        with baglan(url, baslik, ac) as r, open(gecici, "wb") as f:
            beklenen, inen = r.headers.get("Content-Length"), 0
            while blok := r.read(1 << 20):
                inen += len(blok)
                if inen > EN_BUYUK_INDIRME:
                    sys.exit(f"HATA: {url.split('?')[0]} -> dosya 2 GB'tan buyuk, indirilmedi")
                f.write(blok)
        if beklenen and beklenen.isdigit() and inen != int(beklenen):
            sys.exit(f"HATA: {url.split('?')[0]} -> indirme yarida kesildi ({inen}/{beklenen} bayt)")
        os.replace(gecici, dosya)
    except (OSError, http.client.HTTPException) as e:
        sys.exit(f"HATA: {url.split('?')[0]} -> indirilemedi ({e})")
    finally:
        if os.path.exists(gecici):
            os.remove(gecici)


def kaynak_yaz(klasor, kaynak, varlik_id, ad, lisans, url):
    os.makedirs(klasor, exist_ok=True)
    yol = os.path.join(klasor, "KAYNAKLAR.md")
    yeni = not os.path.exists(yol)
    with open(yol, "a", encoding="utf-8") as f:
        if yeni:
            f.write("# Kaynaklar ve lisanslar\n\n")
        f.write(f"- {ad} ({kaynak}, id={varlik_id}) - lisans: {lisans} - {url} - indirildi {date.today()}\n")


def secenek(args, ad, varsayilan=None):
    if ad not in args:
        return varsayilan
    idx = args.index(ad)
    if idx + 1 >= len(args):
        sys.exit(f"HATA: {ad} secenegi icin deger gerekli")
    return args[idx + 1]


def pozisyonel(args):
    cikti, atla = [], False
    for i, a in enumerate(args):
        if atla:
            atla = False
        elif a.startswith("--"):
            atla = True
        else:
            cikti.append(a)
    return cikti


# ---------- Poly Haven (CC0) ----------
def ph_ara(terim, args):
    tur = secenek(args, "--tur", "models")
    d = getir(f"https://api.polyhaven.com/assets?t={tur}")
    kelimeler = terim.lower().split()
    n = 0
    for i, v in d.items():
        metin = " ".join([i, v.get("name", ""), *v.get("tags", []), *v.get("categories", [])]).lower()
        if all(k in metin for k in kelimeler):
            print(f'id={i}  "{v.get("name")}"  [{", ".join(v.get("tags", [])[:6])}]  indirme={v.get("download_count", 0)}')
            n += 1
            if n >= 10:
                break
    print(f"toplam_gosterilen={n}")


def guvenli_ad(parca):
    """Tek segmentli dosya veya klasör adını yol geçişi / özel karakterlere karşı doğrular."""
    temiz = str(parca or "").strip()
    if (
        not temiz
        or temiz in (".", "..")
        or "/" in temiz
        or "\\" in temiz
        or ":" in temiz
        or "\x00" in temiz
        or any(ord(c) < 32 for c in temiz)
    ):
        raise ValueError(f"Güvenlik engeli: geçersiz dosya/klasör adı: {parca!r}")
    return temiz


def guvenli_yol(kok, goreli):
    """`goreli` yolunu `kok` dizini altına kilitler (Path Traversal / symlink kaçışı koruması)."""
    kok_real = os.path.realpath(kok)
    parca = str(goreli or "").replace("\\", "/")
    if not parca or parca.startswith("/") or "\x00" in parca or ":" in parca:
        raise ValueError(f"Güvenlik engeli: geçersiz göreli yol: {goreli!r}")
    hedef = os.path.realpath(os.path.join(kok_real, *parca.split("/")))
    if os.path.commonpath([kok_real, hedef]) != kok_real or hedef == kok_real:
        raise ValueError(f"Güvenlik engeli: hedef dizin dışına çıkış tespit edildi: {goreli!r}")
    return hedef


def guvenli_zip_ac(zp, hedef_dizin, max_bytes=512 * 1024 * 1024, max_files=10000):
    """Zip-Slip, symlink ve Zip Bomb korumalı, 2 aşamalı atomik ZIP çıkarıcı."""
    hedef_real = os.path.realpath(hedef_dizin)
    with zipfile.ZipFile(zp) as z:
        infos = z.infolist()
        # 1. Aşama: Tek bir bayt bile diske yazmadan tüm girdileri doğrula
        plan = []
        planlanan_bayt = 0
        planlanan_dosya = 0
        for info in infos:
            ad = info.filename.replace("\\", "/")
            # Symlink girdilerini reddet (POSIX S_IFLNK = 0o120000)
            if ((info.external_attr >> 16) & 0o170000) == 0o120000:
                raise ValueError(f"Güvenlik engeli: ZIP içinde sembolik bağ reddedildi: {ad}")
            if not ad or ad == "/" or ad.startswith("/") or ":" in ad or "\x00" in ad:
                raise ValueError(f"Güvenlik engeli: ZIP içinde güvensiz yol: {ad}")
            parcalar = [p for p in ad.split("/") if p]
            if any(p == ".." for p in parcalar):
                raise ValueError(f"Güvenlik engeli: ZIP içinde '..' path traversal tespit edildi: {ad}")
            if not parcalar:
                continue
            hedef = os.path.realpath(os.path.join(hedef_real, *parcalar))
            if os.path.commonpath([hedef_real, hedef]) != hedef_real:
                raise ValueError(f"Güvenlik engeli: ZIP hedef dizin dışına çıkıyor: {ad}")
            if info.is_dir():
                plan.append((info, hedef, True))
                continue
            planlanan_dosya += 1
            if planlanan_dosya > max_files:
                raise ValueError(f"Güvenlik engeli: ZIP dosya sayısı sınırı aşıldı (>{max_files})")
            planlanan_bayt += max(info.file_size, 0)
            if planlanan_bayt > max_bytes:
                raise ValueError(f"Güvenlik engeli: ZIP açılmış boyut sınırı aşıldı (>{max_bytes} bayt)")
            plan.append((info, hedef, False))

        # 2. Aşama: Çıkarma; akış sırasında sınır aşılırsa oluşturulan dosyaları temizle
        os.makedirs(hedef_real, exist_ok=True)
        toplam_bayt = 0
        olusturulan_dosyalar = []
        try:
            for info, hedef, is_dir in plan:
                if is_dir:
                    os.makedirs(hedef, exist_ok=True)
                    continue
                os.makedirs(os.path.dirname(hedef), exist_ok=True)
                with z.open(info, "r") as src, open(hedef, "wb") as dst:
                    olusturulan_dosyalar.append(hedef)
                    while True:
                        blok = src.read(65536)
                        if not blok:
                            break
                        toplam_bayt += len(blok)
                        if toplam_bayt > max_bytes:
                            raise ValueError(f"Güvenlik engeli: ZIP açılmış boyut sınırı aşıldı (>{max_bytes} bayt)")
                        dst.write(blok)
        except Exception:
            for yol in reversed(olusturulan_dosyalar):
                try:
                    os.remove(yol)
                except OSError:
                    pass
            raise


def ph_indir(vid, hedef, args):
    coz = secenek(args, "--cozunurluk", "1k")
    vid_ok = guvenli_ad(vid)
    f = getir(f"https://api.polyhaven.com/files/{vid_ok}")
    k = guvenli_yol(hedef, vid_ok)
    if "hdri" in f:
        s = f["hdri"].get(coz) or next(iter(f["hdri"].values()))
        dosya = s["hdr"]["url"]
        kaydet(dosya, guvenli_yol(k, guvenli_ad(os.path.basename(dosya))))
    elif "fbx" in f or "gltf" in f:
        bicim = "fbx" if "fbx" in f else "gltf"   # Unity FBX'i dogal okur; glTF icin paket gerekir
        s = f[bicim].get(coz) or next(iter(f[bicim].values()))
        ana = s[bicim]
        kaydet(ana["url"], guvenli_yol(k, guvenli_ad(os.path.basename(ana["url"]))))
        for yol, e in (ana.get("include") or {}).items():
            inc_url = e.get("url", "") if isinstance(e, dict) else ""
            if urllib.parse.urlparse(inc_url).scheme not in ("http", "https"):
                sys.exit(f"HATA: gecersiz include URL: {inc_url}")
            kaydet(inc_url, guvenli_yol(k, yol))
    else:
        for harita in ("Diffuse", "nor_gl", "Rough", "AO", "Displacement", "arm"):
            if harita in f:
                s = f[harita].get(coz) or next(iter(f[harita].values()))
                u = (s.get("jpg") or s.get("png") or next(iter(s.values())))["url"]
                kaydet(u, guvenli_yol(k, guvenli_ad(os.path.basename(u))))
    kaynak_yaz(hedef, "polyhaven", vid_ok, vid_ok, "CC0", f"https://polyhaven.com/a/{vid_ok}")
    print(f"indirildi: {k}")


# ---------- ambientCG (CC0) ----------
def ac_ara(terim, args):
    d = getir("https://ambientcg.com/api/v2/full_json?" + urllib.parse.urlencode({"q": terim, "limit": 10}))
    for a in d.get("foundAssets", []):
        print(f'id={a["assetId"]}  {a.get("displayName")}  tur={a.get("dataType")}  [{a.get("tags", [])[:5]}]')
    print(f'toplam={d.get("numberOfResults", 0)}')


def ac_indir(vid, hedef, args):
    coz = secenek(args, "--cozunurluk", "1K-JPG")
    vid_ok = guvenli_ad(vid)
    d = getir("https://ambientcg.com/api/v2/full_json?" + urllib.parse.urlencode({"id": vid_ok, "include": "downloadData"}))
    if not d.get("foundAssets"):
        sys.exit(f"HATA: ambientCG'de boyle bir varlik yok: {vid_ok}")
    a = d["foundAssets"][0]
    for v in a["downloadFolders"]["default"]["downloadFiletypeCategories"]["zip"]["downloads"]:
        if v["attribute"] == coz:
            k = guvenli_yol(hedef, vid_ok)
            zp = guvenli_yol(k, guvenli_ad(os.path.basename(v["fileName"])))
            kaydet(v["downloadLink"], zp)
            guvenli_zip_ac(zp, k)
            os.remove(zp)
            kaynak_yaz(hedef, "ambientcg", vid_ok, a.get("displayName", vid_ok), "CC0", f"https://ambientcg.com/a/{vid_ok}")
            print(f"indirildi: {k}")
            return
    sys.exit("HATA: bu cozunurluk yok. Secenekler: " + ", ".join(
        v["attribute"] for v in a["downloadFolders"]["default"]["downloadFiletypeCategories"]["zip"]["downloads"]))


# ---------- Freesound (lisans ses basina degisir) ----------
def fs_lisans(url):
    """https://creativecommons.org/licenses/by-nc/3.0/ -> CC-BY-NC-3.0 ; publicdomain/zero -> CC0"""
    if "zero" in url:
        return "CC0"
    p = [x for x in url.rstrip("/").split("/") if x]
    ad = "CC-" + "-".join(p[-2:]).upper()
    return ad + (" (ticari degil, indirilemez)" if "NC" in ad else "")


def fs_ara(terim, args):
    t = anahtar("FREESOUND_KEY")
    p = {"query": terim, "page_size": 10, "fields": "id,name,duration,license,username,tags"}
    d = getir("https://freesound.org/apiv2/search/text/?" + urllib.parse.urlencode(p), baslik={"Authorization": f"Token {t}"})
    for s in d.get("results", []):
        print(f'id={s["id"]}  "{s["name"]}"  {s["duration"]:.1f}sn  {fs_lisans(s["license"])}  by {s["username"]}')
    print(f'toplam={d.get("count", 0)}')


def fs_indir(sid, hedef, args):
    t = anahtar("FREESOUND_KEY")
    sid_ok = guvenli_ad(sid)
    s = getir(f"https://freesound.org/apiv2/sounds/{sid_ok}/", baslik={"Authorization": f"Token {t}"})
    lis = s["license"]
    if "nc" in lis.lower() or "noncommercial" in lis.lower():
        sys.exit(f"HATA: lisans ticari kullanima kapali ({lis}). Baska ses sec.")
    u = s["previews"]["preview-hq-mp3"]   # orijinal dosya OAuth ister; hq onizleme anahtarla iner
    dosya = guvenli_yol(hedef, f"{sid_ok}_{re.sub(r'[^a-z0-9]+', '-', s['name'].lower())[:40]}.mp3")
    kaydet(u, dosya)
    kaynak_yaz(hedef, "freesound", sid_ok, s["name"], lis, s["url"] + f" (yazar: {s['username']})")
    print(f"indirildi: {dosya}  lisans: {lis}")


# ---------- Sketchfab (indirilebilir modeller; lisans modele gore) ----------
def sk_ara(terim, args):
    p = {"type": "models", "q": terim, "downloadable": "true", "count": 24, "sort_by": "-likeCount"}
    d = getir("https://api.sketchfab.com/v3/search?" + urllib.parse.urlencode(p))
    n = 0
    for m in d.get("results", []):
        lis = (m.get("license") or {}).get("label", "?")
        if lis in SK_LISANS:
            print(f'uid={m["uid"]}  "{m["name"]}"  {m.get("faceCount", "?")} yuz  lisans={lis}  by {m["user"]["username"]}')
            n += 1
    print(f"toplam_gosterilen={n} (yalnizca CC0/CC-BY)")


# Store "Standard"/"Editorial" ve ShareAlike/NC/ND disarida: oyunda yalnizca CC0 ve CC-BY
SK_LISANS = {"CC0 Public Domain", "CC Attribution"}


def sk_indir(uid, hedef, args):
    t = anahtar("SKETCHFAB_TOKEN")
    uid_ok = guvenli_ad(uid)
    m = getir(f"https://api.sketchfab.com/v3/models/{uid_ok}")
    lis = (m.get("license") or {}).get("label", "?")
    if lis not in SK_LISANS:
        sys.exit(f"HATA: lisans oyuna uygun degil ({lis}); yalnizca CC0/CC-BY. Baska model sec.")
    d = getir(f"https://api.sketchfab.com/v3/models/{uid_ok}/download", {"Authorization": f"Token {t}"})
    u = (d.get("gltf") or d.get("source") or {}).get("url")
    if not u:
        sys.exit("HATA: indirme baglantisi yok (model indirilebilir degil).")
    k = guvenli_yol(hedef, uid_ok)
    zp = guvenli_yol(k, "model.zip")
    kaydet(u, zp)
    guvenli_zip_ac(zp, k)
    os.remove(zp)
    kaynak_yaz(hedef, "sketchfab", uid_ok, m["name"], lis, m["viewerUrl"] + f" (yazar: {m['user']['username']})")
    print(f"indirildi: {k}  lisans: {lis}")


# ---------- OpenGameArt (API yok, HTML; muzik/ses/2B) ----------
OGA = "https://opengameart.org"
OGA_TUR = {"muzik": 12, "ses": 13, "2d": 9, "3d": 10, "doku": 14}
# CC0, CC-BY 3.0/4.0, OGA-BY 3.0/4.0. GPL ve ShareAlike disarida.
OGA_LISANS = {"CC0": 4, "CC-BY 3.0": 2, "CC-BY 4.0": 17981, "OGA-BY 3.0": 10310, "OGA-BY 4.0": 31772}
OGA_UZANTI = (".mp3", ".ogg", ".wav", ".flac", ".zip", ".png", ".fbx", ".blend", ".glb", ".gltf")


def oga_sayfa(yol):
    return getir(OGA + yol, ham=True).decode("utf-8", "replace")


def oga_ara(terim, args):
    tur = secenek(args, "--tur", "muzik")
    if tur not in OGA_TUR:
        sys.exit("HATA: --tur " + "|".join(OGA_TUR))
    p = [("keys", terim), ("field_art_type_tid[]", OGA_TUR[tur]), ("sort_by", "count"), ("sort_order", "DESC")]
    p += [("field_art_licenses_tid[]", v) for v in OGA_LISANS.values()]
    s = oga_sayfa("/art-search-advanced?" + urllib.parse.urlencode(p))
    bulunan = re.findall(r'class="art-preview-title"><a href="/content/([^"]+)">([^<]*)</a>', s)
    for slug, ad in bulunan[:10]:
        print(f'id={slug}  "{html.unescape(ad)}"')
    print(f"toplam_gosterilen={min(len(bulunan), 10)} (lisansi indirirken kontrol edilir)")


def oga_indir(slug, hedef, args):
    slug_ok = guvenli_ad(slug)
    if not re.fullmatch(r"[A-Za-z0-9._-]+", slug_ok):
        raise ValueError(f"Güvenlik engeli: geçersiz OpenGameArt kimliği: {slug!r}")
    s = oga_sayfa(f"/content/{slug_ok}")
    lisanslar = re.findall(r"license-name'>([^<]+)<", s)
    uygun = [x for x in lisanslar if x in OGA_LISANS]
    if not uygun:
        sys.exit(f"HATA: lisans oyuna uygun degil ({', '.join(lisanslar) or '?'}). Baska varlik sec.")
    ad = re.search(r"<title>([^|<]+)", s)
    ad = html.unescape(ad.group(1).strip()) if ad else slug_ok
    yazar = re.search(r"field-name-author-submitter.*?<a href=\"/users/[^\"]+\">([^<]+)</a>", s, re.S)
    yazar = yazar.group(1) if yazar else "?"
    dosyalar = s.split("field-name-field-art-files", 1)[-1] if "field-name-field-art-files" in s else s
    linkler = sorted(set(u for u in re.findall(r'href="(https://opengameart\.org/sites/default/files/[^"]+)"', dosyalar)
                         if urllib.parse.unquote(u).lower().endswith(OGA_UZANTI)))
    if not linkler:
        sys.exit("HATA: sayfada indirilebilir dosya bulunamadi.")
    k = guvenli_yol(hedef, slug_ok)
    for u in linkler:
        dosya_adi = guvenli_ad(os.path.basename(urllib.parse.unquote(u.rsplit("/", 1)[1])))
        dosya = guvenli_yol(k, dosya_adi)
        kaydet(u, dosya)
        if dosya.lower().endswith(".zip"):
            guvenli_zip_ac(dosya, os.path.splitext(dosya)[0])
            os.remove(dosya)
    kaynak_yaz(hedef, "opengameart", slug_ok, ad, uygun[0], f"{OGA}/content/{slug_ok} (yazar: {yazar})")
    print(f"indirildi: {k}  ({len(linkler)} dosya)  lisans: {uygun[0]}  yazar: {yazar}")


# ---------- itch.io (ucretsiz asset paketleri: Quaternius, KayKit, Kenney...) ----------
# Hesapsiz akis: sayfa (csrf + cerez) -> POST download_url -> indirme sayfasi -> POST file/<id> -> imzali URL.
# Yalnizca sayfadaki "Asset license" satiri CC0 veya CC-BY ise iner.
ITCH_LISANS = {"assets-cc0": "CC0", "assets-cc-by": "CC-BY 4.0"}
# Tum isleri CC0 olan yazarlar (kendi sitelerinde yazar); sayfada lisans satiri yoksa bunlara CC0 sayilir.
ITCH_CC0_YAZAR = {"quaternius", "kaylousberg", "kenney"}


def itch_ara(terim, args):
    s = getir("https://itch.io/search?" + urllib.parse.urlencode(
        {"type": "games", "classification": "assets", "q": terim}), {"User-Agent": "Mozilla/5.0"}, ham=True).decode("utf-8", "replace")
    gorulen = set()
    for etiket, ad in re.findall(r'(<a [^>]*class="title game_link"[^>]*>)([^<]+)', s):
        m = re.search(r'href="https://([a-z0-9-]+)\.itch\.io/([^"/?]+)"', etiket)
        if not m:
            continue
        yazar, slug = m.groups()
        if (yazar, slug) not in gorulen and len(gorulen) < 10:
            gorulen.add((yazar, slug))
            print(f'id={yazar}/{slug}  "{html.unescape(ad.strip())}"')
    print(f"toplam_gosterilen={len(gorulen)} (lisans ve ucretsiz dosya indirirken kontrol edilir)")


def itch_indir(kimlik, hedef, args):
    import http.cookiejar

    if "/" not in str(kimlik or ""):
        raise ValueError(f"Güvenlik engeli: geçersiz itch.io kimliği (yazar/slug beklenir): {kimlik!r}")
    yazar, slug = str(kimlik).split("/", 1)
    if not re.fullmatch(r"[a-z0-9-]+", yazar):
        raise ValueError(f"Güvenlik engeli: geçersiz itch.io yazar adı: {yazar!r}")
    slug_ok = guvenli_ad(slug)
    if not re.fullmatch(r"[a-z0-9._-]+", slug_ok, re.IGNORECASE):
        raise ValueError(f"Güvenlik engeli: geçersiz itch.io paket adı: {slug!r}")
    sayfa = f"https://{yazar}.itch.io/{slug_ok}"
    ac = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    ua = {"User-Agent": "Mozilla/5.0"}

    def al(url, veri=None):
        with baglan(url, ua, ac, urllib.parse.urlencode(veri).encode() if veri else None) as r:
            return r.read()

    s = al(sayfa).decode("utf-8", "replace")
    m = re.search(r"<td>Asset license</td><td><a href=\"https://itch\.io/game-assets/([a-z0-9-]+)\">([^<]+)<", s)
    if m and m.group(1) in ITCH_LISANS:
        lis = ITCH_LISANS[m.group(1)]
    elif not m and yazar in ITCH_CC0_YAZAR:
        lis = "CC0 (yazarin tum isleri)"
    else:
        sys.exit(f"HATA: lisans oyuna uygun degil ({m.group(2) if m else 'belirtilmemis'}); yalnizca CC0/CC-BY. Baska paket sec.")
    csrf = re.search(r'name="csrf_token" value="([^"]+)"', s)
    if not csrf:
        sys.exit("HATA: indirme formu yok (paket ucretsiz indirilemiyor olabilir).")
    d = json.loads(al(f"{sayfa}/download_url", {"csrf_token": csrf.group(1)}))
    if "url" not in d:
        sys.exit(f"HATA: indirme sayfasi alinamadi ({d.get('errors') or d}).")
    ds = al(d["url"]).decode("utf-8", "replace")
    csrf2 = re.search(r'name="csrf_token" value="([^"]+)"', ds)
    yuklemeler = re.findall(r'data-upload_id="(\d+)".*?class="name" title="([^"]+)"', ds, re.S)
    if not yuklemeler or not csrf2:
        sys.exit("HATA: ucretsiz dosya yok (yalnizca ucretli surumler olabilir).")
    k = guvenli_yol(hedef, slug_ok)
    inen = []
    for uid, ad in yuklemeler:
        f = json.loads(al(f"{sayfa}/file/{uid}?source=game_download", {"csrf_token": csrf2.group(1)}))
        if "url" not in f:
            print(f"atlandi: {ad} ({f.get('errors') or f})")
            continue
        dosya = guvenli_yol(k, guvenli_ad(re.sub(r'[<>:"/\\|?*]', "_", os.path.basename(ad))))
        kaydet(f["url"], dosya, ua, ac)
        if dosya.lower().endswith(".zip"):
            guvenli_zip_ac(dosya, os.path.splitext(dosya)[0])
            os.remove(dosya)
        inen.append(ad)
        print(f"indi: {ad}")
    if not inen:
        sys.exit("HATA: hicbir dosya inmedi.")
    baslik = re.search(r"<title>([^<]+)</title>", s)
    kaynak_yaz(hedef, "itch.io", kimlik, baslik.group(1).split(" by ")[0].strip() if baslik else slug, lis, f"{sayfa} (yazar: {yazar})")
    print(f"indirildi: {k}  lisans: {lis}  yazar: {yazar}")


# ---------- Kenney (CC0; imzali link Referer ister) ----------
def kenney_ara(terim, args):
    s = getir("https://kenney.nl/assets?" + urllib.parse.urlencode({"q": terim}), {"User-Agent": "Mozilla/5.0"}, ham=True).decode("utf-8", "replace")
    slug = list(dict.fromkeys(re.findall(r"href='https://kenney\.nl/assets/([a-z0-9-]+)'", s)))[:10]
    for x in slug:
        print(f"id={x}")
    print(f"toplam_gosterilen={len(slug)}")


def kenney_indir(slug, hedef, args):
    slug_ok = guvenli_ad(slug)
    if not re.fullmatch(r"[a-z0-9-]+", slug_ok):
        raise ValueError(f"Güvenlik engeli: geçersiz Kenney paket adı: {slug!r}")
    sayfa = f"https://kenney.nl/assets/{slug_ok}"
    b = {"User-Agent": "Mozilla/5.0", "Referer": sayfa}
    s = getir(sayfa, b, ham=True).decode("utf-8", "replace")
    if "publicdomain/zero" not in s:
        sys.exit("HATA: sayfada CC0 lisansi gorulmedi. Baska paket sec.")
    m = re.search(r"data-download-id='([0-9a-f]+)'", s)
    if not m:
        sys.exit("HATA: indirme kimligi yok (paket bulunamadi).")
    u = getir(f"https://kenney.nl/download-link/{m.group(1)}", {**b, "Sec-Fetch-Site": "same-origin", "Sec-Fetch-Mode": "cors"}).get("url")
    if not u:
        sys.exit("HATA: indirme baglantisi alinamadi.")
    k = guvenli_yol(hedef, slug_ok)
    zp = guvenli_yol(k, f"{slug_ok}.zip")
    kaydet(u, zp, b)
    guvenli_zip_ac(zp, k)
    os.remove(zp)
    kaynak_yaz(hedef, "kenney", slug_ok, slug_ok, "CC0", sayfa)
    print(f"indirildi: {k}  lisans: CC0")


KAYNAKLAR = {
    "kenney": (kenney_ara, kenney_indir),
    "itch": (itch_ara, itch_indir),
    "opengameart": (oga_ara, oga_indir),
    "polyhaven": (ph_ara, ph_indir),
    "ambientcg": (ac_ara, ac_indir),
    "freesound": (fs_ara, fs_indir),
    "sketchfab": (sk_ara, sk_indir),
}


def main():
    # Windows'ta cikti bir dosyaya ya da Minus'a giderken yerel kod sayfasi kullanilir; oradaki disinda harf betigi durdurmasin.
    for akis in (sys.stdout, sys.stderr):
        if hasattr(akis, "reconfigure"):
            akis.reconfigure(encoding="utf-8", errors="replace")
    a = sys.argv[1:]
    p = pozisyonel(a)
    if len(p) < 3 or p[0] not in ("ara", "indir") or p[1] not in KAYNAKLAR:
        sys.exit(__doc__)
    ara, indir = KAYNAKLAR[p[1]]
    if p[0] == "indir" and len(p) < 4:
        sys.exit("HATA: hedef klasor yok.\n" + __doc__)
    try:
        ara(p[2], a) if p[0] == "ara" else indir(p[2], p[3], a)
    except (ValueError, KeyError, zipfile.BadZipFile) as e:
        sys.exit(f"HATA: {p[1]} islemi tamamlanamadi ({type(e).__name__}: {e})")


if __name__ == "__main__":
    main()
