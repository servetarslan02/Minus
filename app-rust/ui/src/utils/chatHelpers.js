/** Türkçe duyarlı arama anahtarı: "IŞIK", "ışık" ve "İstanbul", "istanbul" eşleşir. */
export function foldTr(text) {
  return String(text ?? "").toLowerCase().replace(/\u0307/g, "").replace(/ı/g, "i");
}

/** `yeni-not.md` doluysa `yeni-not-2.md`, o da doluysa `yeni-not-3.md`… */
export function freeName(wanted, taken) {
  const used = new Set((taken || []).map(foldTr));
  const [, stem, ext] = /^(.*?)(\.[^.]*)?$/.exec(wanted);
  let name = wanted;
  for (let n = 2; used.has(foldTr(name)); n++) name = `${stem}-${n}${ext || ""}`;
  return name;
}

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

const DANGEROUS_JSON_KEYS = new Set(["__proto__", "constructor", "prototype"]);

// Yardımcı: Yarım (streaming) JSON içinden üst seviye string alanlarını güvenle çıkarır
export function parsePartialJsonFields(raw) {
  if (!raw) return null;
  if (typeof raw === "object") return raw;
  const s = String(raw);
  try {
    const parsed = JSON.parse(s);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const safe = Object.create(null);
      for (const [k, v] of Object.entries(parsed)) {
        if (!DANGEROUS_JSON_KEYS.has(k)) safe[k] = v;
      }
      return safe;
    }
  } catch {}

  const len = s.length;
  let i = 0;
  const skipWs = () => {
    while (i < len && (s[i] === " " || s[i] === "\t" || s[i] === "\n" || s[i] === "\r")) i++;
  };
  const readJsonString = () => {
    if (i >= len || s[i] !== '"') return null;
    i++; // opening quote
    let out = "";
    let closed = false;
    while (i < len) {
      const ch = s[i];
      if (ch === '"') {
        i++;
        closed = true;
        break;
      }
      if (ch === "\\") {
        if (i + 1 >= len) {
          // Yarım escape — token henüz bitmedi
          i = len;
          break;
        }
        const esc = s[i + 1];
        if (esc === "n") { out += "\n"; i += 2; }
        else if (esc === "r") { out += "\r"; i += 2; }
        else if (esc === "t") { out += "\t"; i += 2; }
        else if (esc === '"') { out += '"'; i += 2; }
        else if (esc === "\\") { out += "\\"; i += 2; }
        else if (esc === "/") { out += "/"; i += 2; }
        else if (esc === "b") { out += "\b"; i += 2; }
        else if (esc === "f") { out += "\f"; i += 2; }
        else if (esc === "u") {
          if (i + 6 <= len) {
            const hex = s.slice(i + 2, i + 6);
            if (/^[0-9a-fA-F]{4}$/.test(hex)) {
              out += String.fromCharCode(parseInt(hex, 16));
              i += 6;
            } else {
              out += "\\u";
              i += 2;
            }
          } else {
            // Yarım \uXXXX — kalan karakterleri bekle
            i = len;
            break;
          }
        } else {
          out += esc;
          i += 2;
        }
      } else {
        out += ch;
        i++;
      }
    }
    return { value: out, closed };
  };

  skipWs();
  if (i >= len || s[i] !== "{") return null;
  i++;
  const result = Object.create(null);
  let foundAny = false;

  while (i < len) {
    skipWs();
    if (i >= len || s[i] === "}") break;
    if (s[i] === ",") { i++; continue; }
    const keyRes = readJsonString();
    if (!keyRes || !keyRes.closed) break;
    const key = keyRes.value;
    const isDangerousKey = DANGEROUS_JSON_KEYS.has(key);
    skipWs();
    if (i >= len || s[i] !== ":") break;
    i++;
    skipWs();
    if (i >= len) break;

    const ch = s[i];
    if (ch === '"') {
      const valRes = readJsonString();
      if (valRes) {
        if (!isDangerousKey) {
          result[key] = valRes.value;
          foundAny = true;
        }
        if (!valRes.closed) break;
      }
    } else if (ch === "{" || ch === "[") {
      // İç içe nesne/diziyi atla
      let depth = 0;
      let inStr = false;
      let esc = false;
      while (i < len) {
        const c = s[i++];
        if (inStr) {
          if (esc) esc = false;
          else if (c === "\\") esc = true;
          else if (c === '"') inStr = false;
        } else {
          if (c === '"') inStr = true;
          else if (c === "{" || c === "[") depth++;
          else if (c === "}" || c === "]") {
            depth--;
            if (depth === 0) break;
          }
        }
      }
    } else {
      // sayı / boolean / null
      const start = i;
      while (i < len && s[i] !== "," && s[i] !== "}" && !/\s/.test(s[i])) i++;
      const token = s.slice(start, i);
      if (!isDangerousKey) {
        if (token === "true") { result[key] = true; foundAny = true; }
        else if (token === "false") { result[key] = false; foundAny = true; }
        else if (token === "null") { result[key] = null; foundAny = true; }
        else if (token !== "" && !Number.isNaN(Number(token))) { result[key] = Number(token); foundAny = true; }
      }
    }
  }
  return foundAny ? result : null;
}

// Yardımcı: Araç çağrısını id veya isme göre yerinde güncelle (tekrar kart oluşmaz)
export function summarizeToolArgs(args) {
  if (!args) return "";
  const parsed = parsePartialJsonFields(args);
  if (parsed && typeof parsed === "object") {
    if (parsed.command || parsed.cmd) {
      return String(parsed.command || parsed.cmd).replace(/\s+/g, " ").trim().slice(0, 72);
    }
    if (parsed.path || parsed.file_path) {
      const raw = String(parsed.path || parsed.file_path).trim();
      return raw.split(/[\\/]/).pop() || raw.slice(0, 72);
    }
    const candidate = parsed.url || parsed.query || parsed.pattern || parsed.tool || parsed.name || parsed.title || "";
    if (candidate) {
      return String(candidate).replace(/\s+/g, " ").trim().slice(0, 72);
    }
  }
  const s = String(args).replace(/\s+/g, " ").trim();
  if (s.startsWith("{")) return "";
  return s.slice(0, 72);
}

// Sunucunun kendi yazdığı geçici kimlik. Gerçek kimlikler de `call_<zaman>_<sıra>` olabilir; tur ve sıra sayısı kısadır.
const PLACEHOLDER_CALL_ID = /^call_\d{1,4}_t?\d{1,3}$/;

export function upsertToolBlock(blocks, { id, name, argsDelta, argsReplace, resultDelta, result, stdout, stderr, exitCode, isError, durationMs, cached, offloadedPath, fileChanges, aborted, done, partial }) {
  const next = [...(blocks || [])];
  const lowerName = String(name || "").toLowerCase();
  const isBg =
    lowerName.includes("background") ||
    lowerName.includes("async") ||
    lowerName.includes("subagent");

  let idx = -1;
  if (id) {
    idx = next.findIndex((b) => b.type === "tool" && b.id && b.id === id);
  }
  if (idx < 0 && id && name && !PLACEHOLDER_CALL_ID.test(id)) {
    // Akış, gerçek kimlik gelene kadar `call_<tur>_<sıra>` yazar; çağrılar sırayla kesinleşir.
    idx = next.findIndex((b) => b.type === "tool" && !b.done && b.name === name && PLACEHOLDER_CALL_ID.test(b.id));
  }
  if (idx < 0 && name) {
    for (let i = next.length - 1; i >= 0; i--) {
      const b = next[i];
      // Kimlikleri farklı iki çağrı, adları aynı olsa da ayrı karttır.
      if (b.type === "tool" && !b.done && b.name === name && (!id || !b.id)) {
        idx = i;
        break;
      }
    }
  }
  if (idx < 0 && !name && result === undefined) {
    for (let i = next.length - 1; i >= 0; i--) {
      const b = next[i];
      if (b.type === "tool" && !b.done) {
        idx = i;
        break;
      }
    }
  }

  const now = Date.now();
  if (idx >= 0) {
    const prev = next[idx];
    const nextResult =
      result !== undefined
        ? result
        : resultDelta
        ? (prev.result || "") + resultDelta
        : prev.result;
    const bgMatch = String(nextResult || "").match(/"job_id"\s*:\s*"(job_\d+)"|arka plan işine \((job_\d+)\)/i);
    const nextBgJobId = (bgMatch && (bgMatch[1] || bgMatch[2])) || prev.bgJobId || "";
    next[idx] = {
      ...prev,
      id: id || prev.id,
      name: name || prev.name,
      args:
        argsReplace !== undefined
          ? argsReplace
          : argsDelta
          ? (prev.args || "") + argsDelta
          : prev.args,
      result: nextResult,
      stdout: stdout !== undefined ? stdout : prev.stdout,
      stderr: stderr !== undefined ? stderr : prev.stderr,
      exitCode: exitCode !== undefined ? exitCode : prev.exitCode,
      isError: isError !== undefined ? !!isError : prev.isError,
      durationMs: durationMs !== undefined ? durationMs : prev.durationMs,
      cached: cached !== undefined ? !!cached : prev.cached,
      offloadedPath: offloadedPath !== undefined ? offloadedPath : prev.offloadedPath,
      fileChanges: fileChanges !== undefined ? fileChanges : prev.fileChanges,
      aborted: aborted ?? prev.aborted,
      done: done !== undefined ? done : prev.done,
      partial: partial !== undefined ? partial : prev.partial,
      endedAt: done ? now : prev.endedAt,
      bgJobId: nextBgJobId,
      isBackground: prev.isBackground || isBg || Boolean(nextBgJobId),
    };
  } else {
    const initResult = result !== undefined ? result : "";
    const bgMatch = String(initResult || "").match(/"job_id"\s*:\s*"(job_\d+)"|arka plan işine \((job_\d+)\)/i);
    const initBgJobId = (bgMatch && (bgMatch[1] || bgMatch[2])) || "";
    next.push({
      type: "tool",
      id: id || "",
      name: name || "tool",
      args: argsReplace !== undefined ? argsReplace : argsDelta || "",
      result: initResult,
      stdout: stdout !== undefined ? stdout : "",
      stderr: stderr !== undefined ? stderr : "",
      exitCode: exitCode !== undefined ? exitCode : null,
      isError: !!isError,
      durationMs: durationMs || 0,
      cached: !!cached,
      offloadedPath: offloadedPath || "",
      fileChanges,
      aborted,
      done: !!done,
      partial: !!partial,
      startedAt: now,
      endedAt: done ? now : 0,
      bgJobId: initBgJobId,
      isBackground: isBg || Boolean(initBgJobId),
    });
  }
  return next;
}

/** Yanıt bitti ya da durduruldu: sonucu gelmemiş araç artık çalışmıyordur, kartı "çalışıyor" kalmaz. */
export function settleToolBlocks(blocks) {
  return (blocks || []).map((b) => (b?.type === "tool" && !b.done ? { ...b, done: true, partial: false, aborted: true } : b));
}

/** Kartın başlattığı işin güncel durumu. İş numaraları Minus açılınca baştan başlar; bu yüzden süreç numarası da tutmalı. */
export function liveJobOf(block, jobsById) {
  const job = block.bgJobId && !/^(stop|view|list)_/.test(block.name || "") ? jobsById.get(block.bgJobId) : null;
  const pid = String(block.result || "").match(/"pid"\s*:\s*(\d+)|PID: (\d+)/);
  return job && pid && Number(pid[1] || pid[2]) === job.pid ? job : null;
}

const JOB_STATES = { running: "Çalışıyor", done: "Bitti", failed: "Hata verdi", killed: "Durduruldu" };

/** Arka plan araçlarının JSON sonucunu okunur metne çevirir; başka bir metni olduğu gibi bırakır. */
export function backgroundJobText(name, result) {
  if (!/_background_jobs?$/.test(name || "")) return result;
  let data;
  try {
    data = JSON.parse(result);
  } catch {
    return result;
  }
  if (data?.error) return String(data.error);
  const line = (job, withCommand) =>
    [
      JOB_STATES[job.status] || job.status,
      job.job_id,
      `PID ${job.pid}`,
      job.exit_code != null && `çıkış kodu ${job.exit_code}`,
      withCommand && job.command,
    ]
      .filter(Boolean)
      .join(" · ");
  if (Array.isArray(data?.jobs)) return data.jobs.map((job) => line(job, true)).join("\n") || "Arka plan işi yok";
  if (!data?.job_id) return result;
  return [line(data, false), name === "run_background_job" && data.cwd && `Klasör: ${data.cwd}`, data.output].filter(Boolean).join("\n");
}

export function localDateStr(date = new Date()) {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function formatDuration(ms, { showZero = false } = {}) {
  if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) return showZero ? "0sn" : "";
  if (!showZero && ms < 1000) return "";
  const totalSec = showZero ? Math.floor(ms / 1000) : Math.round(ms / 1000);
  if (totalSec < 60) return `${totalSec}sn`;
  const hours = Math.floor(totalSec / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const rem = totalSec % 60;
  if (hours > 0) {
    const parts = [`${hours}sa`];
    if (mins > 0) parts.push(`${mins}dk`);
    if (rem > 0) parts.push(`${rem}sn`);
    return parts.join(" ");
  }
  return rem > 0 ? `${mins}dk ${rem}sn` : `${mins}dk`;
}

// Claude Code /context tarzı kategorili bağlam dağılım çubuğu ve açılır paneli


export function extractPlainText(msg) {
  if (msg.blocks && msg.blocks.length) {
    return msg.blocks
      .filter((b) => b.type === "text")
      .map((b) => b.text)
      .join("\n\n");
  }
  return msg.content || "";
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

const READ_TOOL_NAMES = new Set(["read_file", "list_directory"]);
const SEARCH_TOOL_NAMES = new Set(["search_files", "find_files", "rag_search", "memory_search", "web_search", "find_tool"]);
const EDIT_TOOL_NAMES = new Set(["edit_file", "write_file"]);
const SHELL_TOOL_NAMES = new Set(["powershell", "shell", "run_background_job", "view_background_job", "list_background_jobs", "stop_background_job"]);

export function summarizeToolGroup(items) {
  let readCnt = 0;
  let searchCnt = 0;
  let editCnt = 0;
  let shellCnt = 0;
  let otherCnt = 0;
  let totalDurMs = 0;
  let errCount = 0;
  let runningBlock = null;
  let total = 0;
  for (const it of items || []) {
    const b = it?.block || it;
    if (!b || (b.type && b.type !== "tool")) continue;
    total += 1;
    const name = String(b.name || "");
    if (READ_TOOL_NAMES.has(name)) readCnt += 1;
    else if (SEARCH_TOOL_NAMES.has(name)) searchCnt += 1;
    else if (EDIT_TOOL_NAMES.has(name)) editCnt += 1;
    else if (SHELL_TOOL_NAMES.has(name)) shellCnt += 1;
    else otherCnt += 1;
    if (b.isError) errCount += 1;
    if (!b.done) runningBlock = b;
    const d = b.durationMs > 0 ? b.durationMs : b.endedAt && b.startedAt ? Math.max(0, b.endedAt - b.startedAt) : 0;
    totalDurMs += d;
  }
  const parts = [];
  if (readCnt > 0) parts.push(`${readCnt} okuma`);
  if (searchCnt > 0) parts.push(`${searchCnt} arama`);
  if (editCnt > 0) parts.push(`${editCnt} düzenleme`);
  if (shellCnt > 0) parts.push(`${shellCnt} komut`);
  if (otherCnt > 0) parts.push(`${otherCnt} diğer`);
  return {
    total,
    breakdown: parts.join(", "),
    totalDurMs,
    errCount,
    runningBlock,
  };
}
