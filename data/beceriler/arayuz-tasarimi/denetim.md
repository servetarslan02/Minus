# Tasarım denetimi: kusurları bul

Kullanıcı yalnızca eleştiri istediyse **hiçbir dosyayı değiştirme**; rapor ver, hangilerini düzelteceğini sor.

## 1. Kaynak taraması
`python "${CLAUDE_SKILL_DIR}/denetim.py" <proje_klasörü ya da dosya>`

`HATA` satırları erişimi ya da işlevi bozar. `UYARI` satırları şablon izi ya da zayıf işçiliktir ve bağlama bağlıdır: markanın moru varsa mor kusur değildir. Her birini kodda doğrula.

## 2. Açık sayfada ölçüm
Sayfayı `browser_control` ile aç. Önce 375x812, sonra 1280x800 boyutunda `browser_take_screenshot` al ve `browser_evaluate` ile bunu çalıştır:

```js
() => {
  const say = s => (s.match(/[\d.]+/g) || []).map(Number), ad = e => e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') + ' "' + (e.innerText || e.ariaLabel || '').trim().slice(0, 25) + '"';
  const par = c => { const [r, g, b] = c.map(v => (v /= 255) <= .03928 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4); return .2126 * r + .7152 * g + .0722 * b; };
  const zemin = e => { for (; e; e = e.parentElement) { const s = getComputedStyle(e), c = say(s.backgroundColor); if (s.backgroundImage !== 'none') return null; if (c.length && (c[3] ?? 1) > .99) return c.slice(0, 3); } return [255, 255, 255]; };
  const r = { yatayTasma: document.documentElement.scrollWidth - innerWidth, kontrast: [], kucukHedef: [], etiketsiz: [], kesilen: [], kirikResim: [] };
  for (const e of document.body.querySelectorAll('*')) {
    const k = e.getBoundingClientRect(), s = getComputedStyle(e);
    if (!k.width || !k.height || s.visibility === 'hidden') continue;
    if (e.tagName === 'IMG' && e.complete && !e.naturalWidth) r.kirikResim.push(e.src);
    if (e.matches('button,a[href],input,select,textarea,[role=button]')) {
      if ((k.width < 24 || k.height < 24) && s.display !== 'inline') r.kucukHedef.push(ad(e) + ' ' + Math.round(k.width) + 'x' + Math.round(k.height));
      if (!(e.innerText || e.ariaLabel || e.getAttribute('aria-labelledby') || e.title || e.labels?.length || e.querySelector('img[alt]:not([alt=""]),title') || e.type === 'hidden')) r.etiketsiz.push(ad(e));
    }
    if (![...e.childNodes].some(n => n.nodeType === 3 && n.data.trim())) continue;
    if (e.scrollWidth > e.clientWidth + 2 && s.overflowX === 'hidden') r.kesilen.push(ad(e));
    const z = zemin(e), y = say(s.color), boy = parseFloat(s.fontSize);
    if (!z || (y[3] ?? 1) < .99) continue;
    const [a, b] = [par(z), par(y.slice(0, 3))].sort((m, n) => n - m), o = (a + .05) / (b + .05);
    if (o < (boy >= 24 || (boy >= 18.66 && s.fontWeight >= 700) ? 3 : 4.5)) r.kontrast.push(ad(e) + ' ' + o.toFixed(1));
  }
  for (const k in r) if (Array.isArray(r[k])) r[k] = [...new Set(r[k])].slice(0, 12);
  return r;
}
```
Resim ya da gradyan üstündeki yazıyı ölçmez; ona görüntüde bak. `oklch` gibi yeni renk biçimlerinde kontrast sonucu güvenilmez.

## 3. Gözle bakılacaklar
- **Ürüne özgü mü?** Aynı sayfa başka bir ürüne aynen konabilir mi?
- **Sıra:** 5 saniyede en önemli şey ve yapılacak iş belli mi? Bir ekranda tek ana düğme.
- **Kalabalık:** aynı anda 4'ten çok seçenek varsa grupla ya da gizle.
- **Yakınlık:** ilişkili öğeler birbirine, başlık kendi içeriğine yakın mı?
- **Tutarlılık:** aynı iş aynı görünüm ve aynı adla mı? Köşe, gölge, boşluk tek ölçekten mi?
- **Durumlar:** yükleniyor, boş, hata, uzun metin, tek öğe.
- **Klavye:** `Tab` sırası mantıklı, odak görünür, `Esc` pencereyi kapatır.
- **Yazılar:** terim yok, düğme ne olacağını söylüyor, hata çözümü söylüyor.
- **Hareket:** `hareket.md` ile karşılaştır.

## 4. Rapor
Bir cümleyle genel durum, iyi olan iki şey, sonra önem sırasıyla:

| Önem | Kullanıcının karşılaştığı sorun | Yer (dosya:satır) | Çözüm |
|---|---|---|---|

- **Önce:** işi engelliyor ya da okunamıyor. **Sonra:** zorlaştırıyor. **İnce:** görünüm.
- Yalnızca gördüğün ya da ölçtüğün kusuru yaz. Emin olmadığını "bakılmalı" diye ayır. Görüntüye bakamadıysan söyle.
- Düzeltme istenirse hepsini uygula, sonra 1. ve 2. adımı yeniden çalıştır.
