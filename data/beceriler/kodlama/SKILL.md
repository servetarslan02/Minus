---
name: kodlama
description: Kod yazma, hata ayıklama (bug), yeniden düzenleme (refactor), test çalıştırma ve git işleri; Python, JavaScript/TypeScript ve diğer diller.
metadata:
  version: "1.4"
---

# Kodlama is akisi

## 1. Anla
- Proje kokunde `AGENTS.md`, `README.md`, paket dosyasini (`package.json`, `pyproject.toml`, `go.mod`, `*.csproj` vb.) oku: dil, calistirma ve test komutlari.
- `git status --short` ve `git log --oneline -10` (`powershell`) ile mevcut durumu gor. Kullanicinin kaydedilmemis degisiklikleri varsa onlari bozma.
- Degistirecegin kodu ve onu cagiran yerleri `search_files` ile bul ve `read_file` ile OKU; tahminle kod yazma.
- Cok dosyali buyuk kod tabanlarinda sembol tanimi, referans agaci veya guvenli yeniden adlandirma gerekiyorsa `find_tool("find symbol references")` ile uygun araci bul.

## 2. Planla
- Birden fazla dosya veya adim varsa `manage_todos` ile kisa plan yaz (adimlari tek seferde `batch_create`, biteni `update`).
- En kucuk dogru degisikligi hedefle; istenmeyen yeniden duzenleme, bicim degisikligi veya bagimlilik ekleme yapma.

## 3. Uygula
- Dosyalari `edit_file` ile hedefli degistir; tum dosyayi bastan yazma (yeni dosya haric).
- Mevcut kod stiline, isimlendirmeye ve klasor yapisina uy.
- Paket/modul adini hafizadan yazma: kurulu surumun kaynagina bak (`node_modules/<paket>/package.json` ve `exports`, Python'da `pip show -f <paket>` ya da `site-packages`). Ayni "bulunamadi / no module / has no exported member" hatasi 2 kez gelirse tahmini birak, kaynagi oku.
- Kullanacagin kutuphane, framework veya dil ozelligindeki bir API'den (fonksiyon adi, parametre, surum) emin degilsen YAZMADAN ONCE guncel belgeye bak: `call_expert_tool(server: "context7", tool: "resolve-library-id", args)` ve `query-docs` ile ilgili kismi cek (Rust, C++, CSS/MDN, React, Tailwind, Next.js, TypeScript, Three.js, Python ve cogu kutuphane var). `context7` bagli degilse resmi belgeyi `web_search` ile bul. Projenin kendi paket surumune uy. Hatirladigin eski bir API'yi dogru varsayma.
- Gizli bilgi (anahtar, parola) koda yazma; ortam degiskeni kullan.

## 4. Dogrula
- `edit_file`/`write_file` degisikliklerinde once sozdizimi ve derleme kontrolu yap (Rust `cargo check --offline`, JS/JSX `vite build`, Python `pyright`). Test varsa calistir.
- Projenin kendi komutlariyla derle / lint / test calistir (ornek: `npm test`, `pytest`, `go test ./...`, `dotnet test`).
- Tip/hata kontrolu: Python icin `pyright <dosya veya klasor>`, TypeScript icin `npx tsc --noEmit`; Python lint icin `ruff check <yol>`. Komut kurulu degilse bunu soyle, kurmadan once sor.
- Proje ruff/black veya prettier kullaniyorsa yalnizca degistirdigin dosyayi o aracla bicimlendir.
- Uzun suren derleme/test veya sunucu icin `run_background_job` kullan; cikisini oku.
- Hata "is not a function", "has no exported member", "deprecated", "unknown option" gibi API uyumsuzlugu gosteriyorsa tahminle duzeltme: `query-docs` ile dogru kullanimi bul, sonra duzelt.
- Test basarisizsa hatayi oku, duzelt, tekrar calistir. Gecmeyen bir seyi "calisiyor" diye raporlama.

## 5. Git
- Commit ve push'u yalnizca kullanici isterse yap. Commit mesaji: kisa, emir kipinde, ne ve neden.
- `git push --force`, `git reset --hard`, `git clean -fd` gibi geri alinamaz komutlardan once ONAY al.

## 6. Raporla
- Hangi dosyalarda ne degisti (dosya:satir), nasil dogrulandi, kalan isler/riskler. Kod bloklarini gereksiz yere tekrar yapistirma.

## Bilmedigin bir kutuphane/hata icin
Once `resolve-library-id` + `query-docs` (Context7). Orada yoksa ya da hata mesajiysa `web_search` ile ara, `web_fetch_content` ile oku; surum uyumuna dikkat et.
