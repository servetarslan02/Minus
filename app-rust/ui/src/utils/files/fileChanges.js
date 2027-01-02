// Sohbette değişen dosyalar: araç olaylarından net bir liste çıkarır. Sunucunun ölçtüğü `fileChanges` esastır;
// eski sohbetlerde (kaydında ölçüm yok) aracın parametresi ve sonucu okunur.

import { TOOL } from "../chat/toolNames.js";

const FILE_TOOLS = new Set([TOOL.EDIT_FILE, TOOL.WRITE_FILE]);
const MAX_LCS_CELLS = 1_000_000;

export const baseName = (path) => String(path || "").split(/[\\/]/).pop() || String(path || "");

/** Windows'ta aynı dosyanın farklı yazılışları (`\` ve `/`, büyük ve küçük harf) tek anahtardır. */
export function pathKey(path) {
  return String(path || "").trim().replace(/^\\\\\?\\/, "").replace(/\\/g, "/").replace(/\/(\.\/)+/g, "/").toLowerCase();
}

const splitLines = (text) => {
  const lines = String(text || "").replace(/\r\n?/g, "\n").split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  return lines;
};

/** İki metnin satır farkı: `{ type: "ctx" | "add" | "del", oldLine, newLine, text }`. */
export function lineDiff(beforeText, afterText, { ignoreWhitespace = false, oldStart = 1, newStart = 1 } = {}) {
  const a = splitLines(beforeText);
  const b = splitLines(afterText);
  const eq = ignoreWhitespace ? (x, y) => x.trim() === y.trim() : (x, y) => x === y;
  let head = 0;
  while (head < a.length && head < b.length && eq(a[head], b[head])) head += 1;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && eq(a[a.length - 1 - tail], b[b.length - 1 - tail])) tail += 1;

  const rows = [];
  const ctx = (i, j) => rows.push({ type: "ctx", oldLine: oldStart + i, newLine: newStart + j, text: b[j] });
  const del = (i) => rows.push({ type: "del", oldLine: oldStart + i, newLine: null, text: a[i] });
  const add = (j) => rows.push({ type: "add", oldLine: null, newLine: newStart + j, text: b[j] });
  for (let i = 0; i < head; i++) ctx(i, i);

  const n = a.length - head - tail;
  const m = b.length - head - tail;
  if (n * m > MAX_LCS_CELLS) {
    for (let i = 0; i < n; i++) del(head + i);
    for (let j = 0; j < m; j++) add(head + j);
  } else {
    const w = m + 1;
    const best = new Uint32Array((n + 1) * w);
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        best[i * w + j] = eq(a[head + i], b[head + j]) ? best[(i + 1) * w + j + 1] + 1 : Math.max(best[(i + 1) * w + j], best[i * w + j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    while (i < n || j < m) {
      if (i < n && j < m && eq(a[head + i], b[head + j])) ctx(head + i++, head + j++);
      else if (j >= m || (i < n && best[(i + 1) * w + j] >= best[i * w + j + 1])) del(head + i++);
      else add(head + j++);
    }
  }
  for (let k = tail; k > 0; k--) ctx(a.length - k, b.length - k);
  return rows;
}

export function countRows(rows) {
  let added = 0;
  let removed = 0;
  for (const r of rows) {
    if (r.type === "add") added += 1;
    else if (r.type === "del") removed += 1;
  }
  return { added, removed };
}

/**
 * Aracın yazdığı diff metnini satırlara çevirir. Araç, değişen parçanın eski ve yeni hâlini olduğu gibi yazar
 * (`- eski` / `+ yeni`); içindeki değişmeyen satırlar burada ayıklanır ve girintiyi kaydıran boşluk atılır.
 */
export function toolDiffRows(toolDiff) {
  const lines = String(toolDiff || "").replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n");
  const signed = lines.filter((l) => /^[-+]/.test(l) && !/^(---|\+\+\+) /.test(l));
  const gap = signed.length > 0 && signed.every((l) => l.length === 1 || l[1] === " ") ? 2 : 1;
  const rows = [];
  let oldN = 1;
  let newN = 1;
  let dels = [];
  let adds = [];
  const flush = () => {
    if (!dels.length && !adds.length) return;
    rows.push(...lineDiff(dels.join("\n") + (dels.length ? "\n" : ""), adds.join("\n") + (adds.length ? "\n" : ""), { oldStart: oldN, newStart: newN }));
    oldN += dels.length;
    newN += adds.length;
    dels = [];
    adds = [];
  };
  for (const line of lines) {
    if (/^(---|\+\+\+) |^diff --git |^index /.test(line)) continue;
    const hunk = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
    if (hunk) {
      flush();
      oldN = Number(hunk[1]) || 1;
      newN = Number(hunk[2]) || 1;
    } else if (line.startsWith("-")) dels.push(line.slice(gap));
    else if (line.startsWith("+")) adds.push(line.slice(gap));
    else if (line) {
      flush();
      rows.push({ type: "ctx", oldLine: oldN++, newLine: newN++, text: line.startsWith(" ") ? line.slice(1) : line });
    }
  }
  flush();
  return rows;
}

/** Sonuç metnindeki ```diff bölümü; kesilmişse kalan kısmı. */
export function diffSection(result) {
  const at = String(result || "").indexOf("```diff\n");
  if (at < 0) return "";
  const rest = result.slice(at + 8);
  const end = rest.lastIndexOf("\n```");
  return (end >= 0 ? rest.slice(0, end) : rest).replace(/\n$/, "");
}

export function parseToolArgs(args) {
  if (args && typeof args === "object") return args;
  try {
    const parsed = JSON.parse(args);
    return parsed && typeof parsed === "object" ? parsed : null;
  } catch {
    return null;
  }
}

const isAbsolute = (p) => /^([A-Za-z]:[\\/]|[\\/])/.test(p);

function changesFromText(block, tool) {
  if (!FILE_TOOLS.has(tool) || block.isError === true) return [];
  const args = parseToolArgs(block.args);
  let path = String(args?.path || args?.file_path || args?.dosya || "").trim();
  // "Düzenlendi: <yol> (Satır 3, 1 değişiklik, 120 bayt)": yolun kendisinde de parantez olabilir.
  const said = String(block.result || "").match(/(?:Düzenlendi|Yazıldı|Yamalandı): ([^\r\n]+)/)?.[1].replace(/\s+\((?:Satır |\d+ (?:bayt|değişiklik)).*$/, "").trim();
  if (said && !isAbsolute(path)) path = said;
  if (!path) return [];
  if (tool === TOOL.WRITE_FILE) {
    return [{ path, kind: "created", added: typeof args?.content === "string" ? splitLines(args.content).length : null, removed: 0 }];
  }
  const diff = diffSection(block.result);
  const exact = typeof args?.old_text === "string" && typeof args?.new_text === "string" && !args.replace_all;
  const rows = diff ? toolDiffRows(diff) : exact ? lineDiff(args.old_text, args.new_text) : [];
  return [{ path, kind: "modified", ...(rows.length ? countRows(rows) : { added: null, removed: null }) }];
}

const sum = (parts, pick) => parts.reduce((n, p) => n + (pick(p) || 0), 0);

/**
 * `skip`: kullanıcının onayladığı ilk değişiklikler. `reverted`: anahtar -> geri alındığı andaki değişiklik sırası;
 * dosya sonra yeniden değişirse listeye geri döner. `files` ilk değiştiği sıradadır, `newestFirst` ile gösterilir.
 */
export function collectFileChanges(messages, { skip = 0, reverted } = {}) {
  const skipCount = Number.isFinite(skip) && skip > 0 ? Math.floor(skip) : 0;
  const map = new Map();
  const undone = new Map();
  let total = 0;
  let lastMsg = -1;

  const apply = (c, toolDiff, measured) => {
    let key = pathKey(c.path);
    const into = total <= (Number(reverted?.[key]) || 0) ? undone : map;
    let entry = into.get(key);
    if (c.kind === "renamed" && c.from) {
      const fromKey = pathKey(c.from);
      const moved = into.get(fromKey);
      into.delete(fromKey);
      entry = { ...(moved || { kind: "renamed", parts: new Map(), toolDiffs: [] }), from: moved?.from || (moved?.kind === "created" ? "" : c.from) };
    } else if (!entry) {
      entry = { kind: c.kind, parts: new Map(), toolDiffs: [], from: "" };
    } else if (c.kind === "deleted") {
      if (entry.kind === "created") {
        into.delete(key);
        return;
      }
      entry = { ...entry, kind: "deleted" };
    } else if (entry.kind === "deleted") {
      entry = { ...entry, kind: "modified" };
    } else if (c.kind === "created" && entry.kind === "created") {
      // Eski kayıtta üstüne yazma da "oluşturma" görünür: dosyanın hâli son yazılandır.
      entry = { ...entry, parts: new Map(), toolDiffs: [] };
    }
    if (c.added != null || c.removed != null) {
      // Aynı anlık görüntüye göre ölçülen sayılar birbirinin yerine geçer, üst üste eklenmez.
      entry.parts.set(c.snapshot ?? `#${total}`, { added: c.added || 0, removed: c.removed || 0 });
    }
    if (c.snapshot != null && entry.since == null && entry.kind !== "created") entry.since = c.snapshot;
    if (toolDiff) entry.toolDiffs.push(toolDiff);
    entry.measured = measured;
    entry.path = c.path;
    entry.seq = total;
    into.set(key, entry);
  };

  (Array.isArray(messages) ? messages : []).forEach((m, idx) => {
    if (m?.role !== "assistant") return;
    for (const b of m.blocks || []) {
      if (b?.type !== "tool" || b.done === false) continue;
      const tool = String(b.name || "").trim().replace(/^core\./, "");
      const measured = Array.isArray(b.fileChanges) ? b.fileChanges : null;
      for (const c of measured || changesFromText(b, tool)) {
        if (!c?.path) continue;
        total += 1;
        if (total <= skipCount) continue;
        lastMsg = idx;
        apply(c, tool === TOOL.EDIT_FILE ? diffSection(b.result) : "", Boolean(measured));
      }
    }
  });

  const finish = (entries) =>
    Array.from(entries, ([key, e]) => {
      const parts = [...e.parts.values()];
      const added = sum(parts, (p) => p.added);
      const removed = sum(parts, (p) => p.removed);
      const created = e.kind === "created";
      return {
        key,
        path: e.path,
        name: baseName(e.path),
        from: e.from || "",
        kind: e.from && e.kind !== "deleted" && !created ? "renamed" : e.kind,
        counted: parts.length > 0,
        added: created ? Math.max(0, added - removed) : added,
        removed: created ? 0 : removed,
        createdInSession: created,
        since: e.since ?? null,
        // Önceki hâli saklanan dosya geri alınabilir; eski sohbetlerde saklanıp saklanmadığını sunucu bilir.
        undoable: !created && (e.since != null || !e.measured),
        seq: e.seq,
        toolDiff: e.toolDiffs.join("\n"),
      };
    });
  return { files: finish(map), reverted: finish(undone), signature: `${lastMsg}:${map.size}:${total}`, totalMutations: total };
}

/**
 * Sohbetten mesaj silinince onay ve geri alma kayıtları kalan değişiklik sayısına iner; yoksa sonra yapılan
 * değişiklikler "zaten onaylandı" sayılıp gösterilmezdi.
 */
export function clampMarks(accepted, reverted, messages) {
  const total = collectFileChanges(messages).totalMutations;
  return {
    accepted: Math.min(Number(accepted) || 0, total),
    reverted: Object.fromEntries(Object.entries(reverted || {}).map(([key, at]) => [key, Math.min(Number(at) || 0, total)])),
  };
}

export const newestFirst = (files) => [...(files || [])].sort((a, b) => b.seq - a.seq);

/** Klasör adı satıra sığsın diye sondan iki klasör gösterilir; tam yol ipucunda durur. */
export function shortDir(path) {
  const dirs = String(path || "").replace(/\\/g, "/").split("/").slice(0, -1).filter((d) => d && !/^[A-Za-z]:$/.test(d));
  return dirs.length > 2 ? `…/${dirs.slice(-2).join("/")}` : dirs.join("/");
}
