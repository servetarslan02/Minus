export const FILE_MUTATION_TOOLS = new Set(["dosya_duzenle", "dosya_yaz", "edit_file", "write_file"]);

/**
 * Yüzen pencere koordinatını ebeveyn alan içinde tutar, bozuk (NaN/Infinity) değerleri temizler
 * ve sol/sağ kenara 22px yaklaşınca 16px simetrik kenar boşluğuna mıknatıslar.
 */
export function clampFloatingPos({
  x,
  y,
  parentW,
  parentH,
  elW = 216,
  elH = 140,
  minX = 12,
  minY = 60,
  snapMargin = 12,
  snapThreshold = 22,
  snapEdge = true,
}) {
  const pw = Number.isFinite(parentW) && parentW > 0 ? parentW : 1280;
  const ph = Number.isFinite(parentH) && parentH > 0 ? parentH : 720;
  const ew = Number.isFinite(elW) && elW > 0 ? elW : 216;
  const eh = Number.isFinite(elH) && elH > 0 ? elH : 140;

  const maxX = Math.max(minX, pw - ew - minX);
  const maxY = Math.max(minY, ph - eh - 16);

  const safeX = Number.isFinite(x) ? x : maxX;
  const safeY = Number.isFinite(y) ? y : minY;

  let nx = Math.min(Math.max(safeX, minX), maxX);
  const ny = Math.min(Math.max(safeY, minY), maxY);

  if (snapEdge && maxX > minX + snapThreshold * 2) {
    if (nx - minX <= snapThreshold) {
      nx = Math.min(maxX, Math.max(minX, snapMargin));
    } else if (maxX - nx <= snapThreshold) {
      nx = Math.max(minX, pw - ew - snapMargin);
    }
  }

  return { x: Math.round(nx), y: Math.round(ny) };
}

/**
 * Sağ fark/dosya çekmecesinin (DiffDrawer) genişliğini güvenli sınırda tutar.
 * Varsayılan 440px, alt sınır 320px, üst sınır görünümün %78'i.
 */
export function clampDiffDrawerWidth(width, viewportW = 1440) {
  const vw = Number.isFinite(viewportW) && viewportW > 0 ? viewportW : 1440;
  const minW = 320;
  const maxW = Math.max(minW, Math.round(vw * 0.78));
  const fallback = Math.min(440, maxW);
  const raw = Number.isFinite(width) ? width : fallback;
  return Math.round(Math.min(Math.max(raw, minW), maxW));
}

export function extractSessionFileChanges(messages, skipMutations = 0) {
  const skip = Number.isFinite(skipMutations) && skipMutations > 0 ? Math.floor(skipMutations) : 0;
  const map = new Map();
  let lastMutationMsgIdx = -1;
  let totalMutations = 0;
  (Array.isArray(messages) ? messages : []).forEach((m, idx) => {
    if (m?.role !== "assistant") return;
    for (const b of m.blocks || []) {
      if (b?.type !== "tool" || !FILE_MUTATION_TOOLS.has(b.name)) continue;
      let p = "";
      let parsedArgs = null;
      if (b.args) {
        try {
          parsedArgs = typeof b.args === "string" ? JSON.parse(b.args) : b.args;
          p = String(parsedArgs?.dosya || parsedArgs?.path || parsedArgs?.file_path || "").trim();
        } catch {}
      }
      if (!p && typeof b.result === "string") {
        const match = b.result.match(/(?:Düzenlendi|Yazıldı):\s*([^\r\n(]+)/);
        if (match) p = match[1].trim();
      }
      if (!p) continue;
      totalMutations += 1;
      // Onaylanmış (acceptedCount) önceki dosya mutasyonlarını atla — yalnızca onay sonrası yenileri göster
      if (totalMutations <= skip) continue;
      lastMutationMsgIdx = idx;
      const name = p.split(/[\\/]/).pop() || p;
      let added = 0;
      let removed = 0;
      let toolDiff = "";
      if (typeof b.result === "string" && b.result.includes("```diff\n")) {
        const i = b.result.indexOf("```diff\n");
        const rest = b.result.slice(i + 8);
        const end = rest.lastIndexOf("```");
        toolDiff = (end >= 0 ? rest.slice(0, end) : rest).replace(/\n$/, "");
        for (const ln of toolDiff.split("\n")) {
          if (ln.startsWith("+") && !ln.startsWith("+++")) added += 1;
          else if (ln.startsWith("-") && !ln.startsWith("---")) removed += 1;
        }
      } else if (
        (b.name === "dosya_yaz" || b.name === "write_file") &&
        parsedArgs &&
        typeof parsedArgs.content === "string"
      ) {
        const norm = parsedArgs.content.replace(/\r\n/g, "\n");
        const lineCnt = norm.length === 0 ? 0 : norm.replace(/\n$/, "").split("\n").length;
        added += lineCnt;
      }
      const prev = map.get(p);
      const isWriteTool = b.name === "dosya_yaz" || b.name === "write_file";
      if (isWriteTool) {
        map.set(p, {
          path: p,
          name,
          added,
          removed: 0,
          createdInSession: true,
          toolDiff: prev?.toolDiff || "",
        });
      } else if (prev?.createdInSession) {
        const netAdded = Math.max(0, (prev.added || 0) + added - removed);
        map.set(p, {
          path: p,
          name,
          added: netAdded,
          removed: 0,
          createdInSession: true,
          toolDiff: toolDiff || prev.toolDiff || "",
        });
      } else {
        map.set(p, {
          path: p,
          name,
          added: (prev?.added || 0) + added,
          removed: (prev?.removed || 0) + removed,
          createdInSession: false,
          toolDiff: toolDiff || prev?.toolDiff || "",
        });
      }
    }
  });
  return {
    files: Array.from(map.values()),
    signature: `${lastMutationMsgIdx}:${map.size}:${totalMutations}`,
    totalMutations,
  };
}

/** Eski string biçimli veya yeni { acceptedCount, sig } onay kaydından skip sayısını çözer. */
export function resolveAcceptedMutationCount(record) {
  if (!record) return 0;
  if (typeof record === "number" && Number.isFinite(record)) return Math.max(0, Math.floor(record));
  if (typeof record === "object" && Number.isFinite(record.acceptedCount)) {
    return Math.max(0, Math.floor(record.acceptedCount));
  }
  if (typeof record === "string") {
    const parts = record.split(":");
    const cnt = Number(parts[2]);
    if (Number.isFinite(cnt) && cnt > 0) return Math.floor(cnt);
  }
  return 0;
}
