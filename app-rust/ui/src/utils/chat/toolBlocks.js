// Araç ve arka plan işi kutularının durumu.
// Yardımcı: Araç çağrısını id veya isme göre yerinde güncelle (tekrar kart oluşmaz)
// Sunucunun kendi yazdığı geçici kimlik. Gerçek kimlikler de `call_<zaman>_<sıra>` olabilir; tur ve sıra sayısı kısadır.
import { TOOL } from "./toolNames.js";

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
    const bgMatch = String(nextResult || "").match(/"job_id"\s*:\s*"(job_\w+)"|arka plan işine \((job_\w+)\)/i);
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
    const bgMatch = String(initResult || "").match(/"job_id"\s*:\s*"(job_\w+)"|arka plan işine \((job_\w+)\)/i);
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
  return [line(data, false), name === TOOL.RUN_BACKGROUND_JOB && data.cwd && `Klasör: ${data.cwd}`, data.output].filter(Boolean).join("\n");
}
