// Asistan iletisinin metin ve düşünme parçaları.
// Yardımcı: Asistan mesajına kronolojik blok ekle (sıra asla bozulmaz)
export function appendBlock(blocks, type, chunk) {
  if (!chunk) return blocks;
  const next = [...(blocks || [])];
  const last = next[next.length - 1];
  if (last && last.type === type) {
    next[next.length - 1] = { ...last, text: (last.text || "") + chunk };
  } else {
    next.push({ type, text: chunk });
  }
  return next;
}

/** Ayrı satırda saklanmış metni ekler: önceki metinle arasında boş satır kalır, iki yanıt birbirine yapışmaz. */
export function appendStoredText(blocks, text) {
  const last = blocks?.[blocks.length - 1];
  return appendBlock(blocks, "text", last?.type === "text" && last.text ? `\n\n${text}` : text);
}

/** Sunucu, içeriği görünmeyen yanıtı düzelttiğinde ekrandaki metni de değiştirir; boş metin kalan bloğu kaldırır. */
export function mendText(blocks, from, to) {
  const i = from ? (blocks || []).findLastIndex((b) => b.type === "text" && b.text?.includes(from)) : -1;
  if (i < 0) return blocks;
  const { text } = blocks[i];
  const at = text.lastIndexOf(from);
  const mended = text.slice(0, at) + to + text.slice(at + from.length);
  return mended.trim() ? blocks.with(i, { ...blocks[i], text: to ? mended : mended.trimStart() }) : blocks.toSpliced(i, 1);
}

/** Sohbette "buradan öncesi özetlendi" ayracı. Özet sürerken `pending` kalır, bitince aynı blok güncellenir. */
export function setCompactionBlock(blocks, patch) {
  const next = dropPendingCompaction(blocks);
  next.push({ type: "compaction", ...patch });
  return next;
}

export function dropPendingCompaction(blocks) {
  return (blocks || []).filter((b) => !(b.type === "compaction" && b.pending));
}

const isBlankText = (b) => b?.type === "text" && !String(b.text || "").trim();

/**
 * Art arda 2+ aracı tek iş grubunda toplar. İki aracın arasındaki düşünme ve boş metin grubu bölmez, grubun içinde kalır;
 * ilk araçtan önceki ve son araçtan sonraki düşünme kendi satırında durur.
 */
export function groupAssistantBlocks(blocks) {
  const list = Array.isArray(blocks) ? blocks : [];
  const out = [];
  let i = 0;
  while (i < list.length) {
    const b = list[i];
    if (b?.type !== "tool") {
      if (!isBlankText(b)) out.push({ kind: "block", block: b, index: i });
      i += 1;
      continue;
    }
    let end = i;
    for (let j = i + 1; j < list.length; j++) {
      if (list[j]?.type === "tool") end = j;
      else if (list[j]?.type !== "reasoning" && !isBlankText(list[j])) break;
    }
    if (end === i) out.push({ kind: "block", block: b, index: i });
    else {
      const items = [];
      for (let j = i; j <= end; j++) if (!isBlankText(list[j])) items.push({ block: list[j], index: j });
      out.push({ kind: "tool_group", items, firstIndex: i });
    }
    i = end + 1;
  }
  return out;
}
