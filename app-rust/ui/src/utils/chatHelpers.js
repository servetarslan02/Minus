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

// Yardımcı: Araç çağrısını id veya isme göre yerinde güncelle (tekrar kart oluşmaz)
export function summarizeToolArgs(args) {
  if (!args) return "";
  try {
    const parsed = typeof args === "string" ? JSON.parse(args) : args;
    if (parsed && typeof parsed === "object") {
      const candidate = parsed.command || parsed.cmd || parsed.path || parsed.url || parsed.query || parsed.tool || "";
      if (candidate) {
        return String(candidate).replace(/\s+/g, " ").trim().slice(0, 72);
      }
    }
  } catch {}
  return String(args).replace(/\s+/g, " ").trim().slice(0, 72);
}

export function upsertToolBlock(blocks, { id, name, argsDelta, argsReplace, resultDelta, result, stdout, stderr, exitCode, isError, durationMs, cached, offloadedPath, done, partial }) {
  const next = [...(blocks || [])];
  const lowerName = String(name || "").toLowerCase();
  const isBg =
    lowerName.includes("arka_plan") ||
    lowerName.includes("background") ||
    lowerName.includes("async") ||
    lowerName.includes("subagent");

  let idx = -1;
  if (id) {
    idx = next.findIndex((b) => b.type === "tool" && b.id && b.id === id);
  }
  if (idx < 0 && name) {
    for (let i = next.length - 1; i >= 0; i--) {
      const b = next[i];
      if (b.type === "tool" && !b.done && b.name === name) {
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

export function localDateStr(date = new Date()) {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function formatDuration(ms) {
  if (!ms || ms <= 0) return "";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  return `${(ms / 1000).toFixed(1)}sn`;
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

