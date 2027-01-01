/** Panoya yazar; izin yoksa eski yolla dener. Yazamazsa bunu söyler ve `false` döner. */
export async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text || "");
    return true;
  } catch {}
  try {
    const box = document.createElement("textarea");
    box.value = text || "";
    box.style.cssText = "position:fixed;opacity:0";
    document.body.appendChild(box);
    box.select();
    const ok = document.execCommand("copy");
    box.remove();
    if (ok) return true;
  } catch {}
  window.dispatchEvent(new CustomEvent("minus:toast", { detail: { message: "Kopyalanamadı. Metni seçip Ctrl+C ile kopyalayabilirsin.", kind: "err" } }));
  return false;
}

/** Ekrandaki resmi PNG olarak panoya koyar. Resim öğesiyle okunur: SVG de olur, içerik politikası `fetch(data:)`'yı engeller. */
export async function copyImage(src) {
  const img = new Image();
  img.src = src;
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = img.naturalWidth;
  canvas.height = img.naturalHeight;
  canvas.getContext("2d").drawImage(img, 0, 0);
  const png = await new Promise((ok, no) => canvas.toBlob((b) => (b ? ok(b) : no(new Error("Resim çok büyük"))), "image/png"));
  await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
}

/** Dosyayı indirir. `source` bir adres ya da Blob'dur. */
export function saveAs(source, name) {
  const url = typeof source === "string" ? source : URL.createObjectURL(source);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  if (typeof source !== "string") setTimeout(() => URL.revokeObjectURL(url), 20_000);
}

/** SVG metnini PNG'ye çevirir; arka plan verilmezse saydam kalır. */
export async function svgToPng(svg, { width, height, scale = 2, background } = {}) {
  const img = new Image();
  img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = Math.round((width || img.naturalWidth) * scale);
  canvas.height = Math.round((height || img.naturalHeight) * scale);
  const ctx = canvas.getContext("2d");
  if (background) {
    ctx.fillStyle = background;
    ctx.fillRect(0, 0, canvas.width, canvas.height);
  }
  ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
  return new Promise((ok, no) => canvas.toBlob((b) => (b ? ok(b) : no(new Error("PNG oluşturulamadı"))), "image/png"));
}
