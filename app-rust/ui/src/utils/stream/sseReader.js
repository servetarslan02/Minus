const FLUSH_MS = 40; // ekran saniyede en çok 25 kez güncellenir; gözün fark etmediği kareler işlemciyi modele bırakır

export async function readSseStream(reader, applyEventBatch) {
  const dec = new TextDecoder();
  let buf = "";
  let pendingEvents = [];
  let rafId = null;
  let waiting = 0;
  let lastFlush = 0;

  const scheduleFrame =
    typeof requestAnimationFrame === "function"
      ? requestAnimationFrame
      : (cb) => setTimeout(cb, 16);
  const cancelFrame =
    typeof cancelAnimationFrame === "function" ? cancelAnimationFrame : clearTimeout;

  const flushPending = () => {
    clearTimeout(waiting);
    waiting = 0;
    if (rafId !== null) {
      cancelFrame(rafId);
      rafId = null;
    }
    if (pendingEvents.length) {
      const batch = pendingEvents;
      pendingEvents = [];
      applyEventBatch(batch);
    }
  };

  const scheduleFlush = () => {
    if (rafId !== null || waiting) return;
    const frame = () => {
      waiting = 0;
      rafId = scheduleFrame(() => {
        rafId = null;
        lastFlush = Date.now();
        flushPending();
      });
    };
    const wait = FLUSH_MS - (Date.now() - lastFlush);
    if (wait > 0) waiting = setTimeout(frame, wait);
    else frame();
  };

  const parseLine = (ln) => {
    const clean = ln.endsWith("\r") ? ln.slice(0, -1) : ln;
    if (!clean.startsWith("data:")) return false;
    const p = clean.slice(5).trim();
    if (!p || p === "[DONE]") return false;
    try {
      const ev = JSON.parse(p);
      pendingEvents.push(ev);
      return (
        ev.type === "stream_stopped" ||
        ev.type === "error" ||
        ev.type === "token_usage" ||
        ev.type === "context_compacting" ||
        ev.type === "context_pruned" ||
        ev.type === "context_compacted"
      );
    } catch {
      return false;
    }
  };

  const MAX_SSE_LINE_BUF = 4 * 1024 * 1024;
  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) {
        buf += dec.decode();
        if (buf) {
          for (const ln of buf.split("\n")) parseLine(ln);
          buf = "";
        }
        break;
      }
      buf += dec.decode(value, { stream: true });
      if (buf.length > MAX_SSE_LINE_BUF && !buf.includes("\n")) {
        buf = "";
        continue;
      }
      const lines = buf.split("\n");
      buf = lines.pop() || "";
      if (buf.length > MAX_SSE_LINE_BUF) {
        buf = "";
      }

      let forceFlush = false;
      for (const ln of lines) {
        if (parseLine(ln)) forceFlush = true;
      }
      if (forceFlush) {
        flushPending();
      } else if (pendingEvents.length) {
        scheduleFlush();
      }
    }
  } finally {
    flushPending();
    try {
      reader?.releaseLock?.();
    } catch {}
  }
  return flushPending;
}