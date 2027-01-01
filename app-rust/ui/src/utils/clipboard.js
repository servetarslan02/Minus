/** Panoya yazar. Yazamazsa `false` döner ve bunu söyler; "kopyalandı" yalnız gerçekten yazılınca gösterilir. */
export async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text || "");
    return true;
  } catch {
    window.dispatchEvent(new CustomEvent("minus:toast", { detail: { message: "Kopyalanamadı. Metni seçip Ctrl+C ile kopyalayabilirsin.", kind: "err" } }));
    return false;
  }
}
