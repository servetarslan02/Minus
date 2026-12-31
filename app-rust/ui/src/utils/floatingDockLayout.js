const FILE_MUTATION_TOOLS = new Set([
  "edit_file",
  "write_file",
]);

function normalizeToolName(raw) {
  return String(raw || "").trim().replace(/^core\./, "");
}

function isAbsolutePath(p) {
  return /^[A-Za-z]:[\\/]/.test(p) || p.startsWith("/") || p.startsWith("\\\\");
}

export const SIDEBAR_PX = 268;
const CHAT_MIN_PX = 400;
const PANE_MIN_PX = 360;

/**
 * Kenar çubuğu, sohbet ve sağ paneli pencereye üst üste binmeden sığdırır. `paneWidth` panelin istenen genişliğidir
 * (panel kapalıysa 0). Yer yetmezse önce kenar çubuğu gizlenir, sonra panel daralır; en dar pencerede panel tek kalır.
 */
export function fitLayout({ viewportW, sidebarOpen, paneWidth = 0 }) {
  const free = viewportW - CHAT_MIN_PX;
  const wanted = paneWidth > 0 ? Math.max(PANE_MIN_PX, Math.min(paneWidth, viewportW * 0.5)) : 0;
  const sidebarFits = free - SIDEBAR_PX >= wanted;
  const room = free - (sidebarOpen && sidebarFits ? SIDEBAR_PX : 0);
  const alone = paneWidth > 0 && room < PANE_MIN_PX;
  return {
    sidebarFits,
    chatVisible: !alone,
    paneWidth: paneWidth > 0 ? Math.round(alone ? viewportW : Math.min(Math.max(paneWidth, PANE_MIN_PX), room)) : 0,
  };
}

/**
 * Sağ değişiklik inceleme panelinin (ReviewPanel) genişliğini güvenli sınırda tutar.
 * Varsayılan 440px, alt sınır 320px, üst sınır görünümün %78'i.
 */
export function clampReviewPanelWidth(width, viewportW = 1440) {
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
      const toolName = normalizeToolName(b?.name);
      if (b?.type !== "tool" || !FILE_MUTATION_TOOLS.has(toolName)) continue;
      if (b.isError === true) continue;
      let p = "";
      let parsedArgs = null;
      if (b.args) {
        try {
          parsedArgs = typeof b.args === "string" ? JSON.parse(b.args) : b.args;
          p = String(parsedArgs?.dosya || parsedArgs?.path || parsedArgs?.file_path || "").trim();
        } catch {}
      }
      if (typeof b.result === "string") {
        const match = b.result.match(/(?:Düzenlendi|Yazıldı|Yamalandı):\s*([^\r\n(]+)/);
        if (match) {
          const resultPath = match[1].trim();
          if (!p || (!isAbsolutePath(p) && isAbsolutePath(resultPath))) {
            p = resultPath;
          }
        }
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
        toolName === "write_file" &&
        parsedArgs &&
        typeof parsedArgs.content === "string"
      ) {
        const norm = parsedArgs.content.replace(/\r\n/g, "\n");
        const lineCnt = norm.length === 0 ? 0 : norm.replace(/\n$/, "").split("\n").length;
        added += lineCnt;
      }
      const prev = map.get(p);
      const isWriteTool = toolName === "write_file";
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
          toolDiff: [prev.toolDiff, toolDiff].filter(Boolean).join("\n"),
        });
      } else {
        map.set(p, {
          path: p,
          name,
          added: (prev?.added || 0) + added,
          removed: (prev?.removed || 0) + removed,
          createdInSession: false,
          toolDiff: [prev?.toolDiff, toolDiff].filter(Boolean).join("\n"),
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
