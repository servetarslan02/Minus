---
name: web-testi
description: "Web uygulamasını çalıştırıp sınama (test): yerel sunucuyu (localhost) başlatma, uçtan uca senaryo, form, düğme ve giriş deneme, konsol ve ağ hatası ayıklama, boş, uzun ve hatalı veriyle zorlama, Playwright testi yazma."
license: "Apache-2.0 ve MIT (Anthropic webapp-testing ve Emil Kowalski break-ui becerilerinden uyarlandı; ../_lisanslar/KAYNAKLAR.md)"
metadata:
  version: "1.0"
---

# Web uygulamasını sına

Amaç: uygulamanın söylediğini gerçekten yaptığını görmek. Kodu okumak sınama sayılmaz.

## 1. Hazırla
1. `package.json` (`scripts`), `README.md` ya da giriş dosyasından başlatma komutunu ve portu öğren.
2. Port boş mu: `powershell` ile `Get-NetTCPConnection -LocalPort 5173 -State Listen -ErrorAction SilentlyContinue`. Doluysa o süreci **kapatma**; başka port seç. Minus'un portları 8765, 18081, 47831 kullanılmaz.
3. Sunucuyu `run_background_job` ile başlat (`npm run dev -- --port 5173`) ve `job_id` değerini not et. `powershell` ile başlatma, komut bitmez.
4. Hazır olmasını bekle:
```powershell
$url = "http://localhost:5173"; $son = (Get-Date).AddSeconds(40); $hazir = $false
while (-not $hazir -and (Get-Date) -lt $son) {
  try { Invoke-WebRequest $url -UseBasicParsing -TimeoutSec 3 | Out-Null; $hazir = $true } catch { Start-Sleep -Milliseconds 500 }
}
if ($hazir) { "hazir" } else { "acilmadi" }
```
`acilmadi` ise `view_background_job` ile sunucunun hatasını oku ve önce onu düzelt.

Sunucu istemeyen tek HTML dosyasında bile `npx` ya da `python -m http.server` ile yerel sunucu aç; `file:` adresi engellenebilir.

## 2. Ne sınanacak, yaz
`manage_todos` ile en çok 8 madde: önce ana iş (kullanıcı bu uygulamaya ne için geliyor?), sonra hata yolları. Her madde "şunu yapınca şunu görmeliyim" biçiminde olsun.

## 3. Bak, sonra dokun
Her madde için:
1. `browser_navigate`, ardından `browser_wait_for` ile sayfadaki bir yazıyı bekle. Sabit süre bekleme.
2. `browser_snapshot` ile öğelerin `ref` kimliğini al. Seçici uydurma.
3. İşlemi yap (`browser_click`, `browser_type`, `browser_fill_form`), sonra yeniden snapshot al.
4. **Sonucu doğrula:** beklenen yazı ya da kayıt ekranda mı? Sayfayı yenileyince duruyor mu? Bildirimin çıkması kaydın yapıldığını göstermez.
5. `browser_console_messages` `{"level": "error"}` ve `browser_network_requests`: kırmızı hata, 4xx ve 5xx.

Gerçek hesap, ödeme, e-posta gönderme ya da canlı veriyi değiştiren adımda dur, kullanıcıya sor. Sınama için uydurma veri kullan.

## 4. Zorla
Ana iş çalışınca bunları dene; `read_skill(name="web-testi", file="zor-veri.md")` hazır değerleri verir:
- boş gönder, yanlış biçim, çok uzun ve tek harfli ad, `İ ı ğ ş`, emoji
- sıfır, bir ve çok kayıt
- düğmeye iki kez hızlı bas, geri tuşu, yarıda yenile
- 375 px genişlik, yalnızca klavye
- sunucuyu durdur: uygulama anlaşılır bir hata veriyor mu, yazılan form duruyor mu?

## 5. Hata bulunca
1. En kısa yolla yeniden üret ve adımları yaz.
2. Konsol, ağ isteği ve sunucu çıktısından asıl nedeni bul. Belirtiyi gizleme: boş `catch`, kapatılmış uyarı, uzatılmış bekleme çözüm değildir.
3. Kullanıcı yalnızca sınama istediyse düzeltme, bildir. Düzeltme istendiyse düzelt ve aynı adımları yeniden koş.

## 6. Kalıcı test
Kullanıcı test dosyası isterse ya da projede `playwright.config` varsa `@playwright/test` ile yaz. Projede yoksa kur ve bunu bildir; kurulum tarayıcı da indirir.
```ts
import { test, expect } from "@playwright/test";

test("yeni görev eklenir ve yenileyince durur", async ({ page }) => {
  const hatalar: string[] = [];
  page.on("pageerror", (e) => hatalar.push(e.message));
  await page.goto("/");
  await page.getByLabel("Görev").fill("Işığı kapat");
  await page.getByRole("button", { name: "Ekle" }).click();
  await expect(page.getByText("Işığı kapat")).toBeVisible();
  await page.reload();
  await expect(page.getByText("Işığı kapat")).toBeVisible();
  expect(hatalar).toEqual([]);
});
```
Öğeyi `getByRole` ve `getByLabel` ile bul; `waitForTimeout` kullanma. Testin gerçekten yakaladığını görmek için beklenen değeri bir kez boz, kaldığını gör, geri al.

## 7. Kapat ve bildir
`browser_close`, sonra yalnızca senin başlattığın işi `stop_background_job` ile durdur.

Rapor: çalışanlar bir cümlede; sonra her hata için adımlar, beklenen, olan, neden ve yer (dosya:satır). Denemediğin şeyi "denenmedi" diye yaz.

Herhangi bir sitede gezinme ve form doldurma için `tarayici-otomasyon`, yayın öncesi SEO ve hız için `site-yayin-seo`, görünüm kusuru için `arayuz-tasarimi`.
