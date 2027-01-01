# Tasarım denetimi: kusurları bul

Kullanıcı yalnızca eleştiri istediyse **hiçbir dosyayı değiştirme**; rapor ver, hangilerini düzelteceğini sor.

## 1. Kaynak taraması
`python "${CLAUDE_SKILL_DIR}/denetim.py" <proje_klasörü ya da dosya>`

`HATA` satırları erişimi ya da işlevi bozar. `UYARI` satırları şablon izi ya da zayıf işçiliktir ve bağlama bağlıdır: markanın moru varsa mor kusur değildir. Her birini kodda doğrula.

## 2. Açık sayfada ölçüm
Sayfayı `browser_control` ile aç. Boyutu `browser_resize` ile 375x812 yap, `browser_take_screenshot` al, sonra `browser_evaluate` aracına `function` olarak bunu ver:

```js
() => (window.olc = () => {
  const r = { tasma: document.documentElement.scrollWidth - innerWidth, tasan: [], soluk: [], kucuk: [] };
  const say = s => s.match(/[\d.]+/g).map(Number), lum = c => c.slice(0, 3).reduce((t, v, i) => t + [.2126, .7152, .0722][i] * (v / 255) ** 2.2, .05);
  for (const e of document.body.querySelectorAll('*')) {
    const k = e.getBoundingClientRect(), s = getComputedStyle(e), ad = e.tagName + ' ' + (e.innerText || '').trim().slice(0, 25);
    if (!k.width) continue;
    if (k.right > innerWidth + 1) r.tasan.push(ad);
    if (e.matches('button,input,select,a[class]') && k.height < 24) r.kucuk.push(ad);
    if (![...e.childNodes].some(n => n.nodeType == 3 && n.data.trim())) continue;
    let z = e, c;
    while (z && !((c = say(getComputedStyle(z).backgroundColor))[3] ?? 1)) z = z.parentElement;
    const a = lum(say(s.color)), b = z ? lum(c) : 1.05;
    if (Math.max(a, b) / Math.min(a, b) < (parseFloat(s.fontSize) < 24 ? 4.5 : 3)) r.soluk.push(ad);
  }
  for (const k of ['tasan', 'soluk', 'kucuk']) r[k] = r[k].slice(0, 8);
  return r;
})()
```
Sonra 1280x800 boyutunda görüntüyü yeniden al ve yalnızca `() => olc()` çalıştır; sayfa yenilendiyse işlevi baştan ver.

`tasma` 0'dan büyükse sayfa yana kayıyor, `tasan` nedenini gösterir. `soluk` listesi yaklaşıktır: resim, gradyan ya da yarı saydam zemin üstündeki yazıya ve `oklch` renklere görüntüde bak.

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
