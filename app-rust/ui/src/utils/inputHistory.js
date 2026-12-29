const STORAGE_KEY = "minus_input_history_v1";
const MAX_HISTORY = 80;

export function loadInputHistory() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    const parsed = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((x) => typeof x === "string" && x.trim().length > 0).slice(-MAX_HISTORY);
  } catch {
    return [];
  }
}

export function pushInputHistory(text) {
  const clean = String(text || "").trim();
  if (!clean) return loadInputHistory();
  const prev = loadInputHistory();
  const next = prev[prev.length - 1] === clean ? prev : [...prev, clean].slice(-MAX_HISTORY);
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {}
  return next;
}

/**
 * Oturumdaki kullanıcı mesajları ile kalıcı geçmişi tek bir ardışık-tekrarsız listede birleştirir.
 * En eski başta, en yeni sonda yer alır (terminal / shell geçmişi mantığı).
 */
export function buildPromptHistory(messages, storedHistory = []) {
  const out = [];
  const append = (raw) => {
    const t = String(raw || "").trim();
    if (!t) return;
    if (out[out.length - 1] !== t) out.push(t);
  };
  for (const s of Array.isArray(storedHistory) ? storedHistory : []) append(s);
  for (const m of Array.isArray(messages) ? messages : []) {
    if (m?.role !== "user") continue;
    if (typeof m.content === "string") {
      append(m.content);
    } else if (Array.isArray(m.blocks)) {
      const txt = m.blocks.filter((b) => b?.type === "text" && b.text).map((b) => b.text).join("\n");
      append(txt);
    }
  }
  return out.slice(-MAX_HISTORY);
}

/**
 * Yukarı/Aşağı ok tuşuyla geçmişte gezinir.
 * cursor === -1 iken kullanıcı yeni taslak yazıyordur.
 */
export function stepInputHistory({ history = [], cursor = -1, draft = "", currentInput = "", direction }) {
  if (!Array.isArray(history) || history.length === 0) {
    return { changed: false, cursor, draft, nextInput: currentInput };
  }
  if (direction === "up") {
    if (cursor === -1) {
      const nextCursor = history.length - 1;
      return {
        changed: true,
        cursor: nextCursor,
        draft: currentInput,
        nextInput: history[nextCursor],
      };
    }
    const nextCursor = Math.max(0, cursor - 1);
    return {
      changed: nextCursor !== cursor,
      cursor: nextCursor,
      draft,
      nextInput: history[nextCursor],
    };
  }
  if (direction === "down") {
    if (cursor === -1) {
      return { changed: false, cursor: -1, draft, nextInput: currentInput };
    }
    if (cursor >= history.length - 1) {
      return {
        changed: true,
        cursor: -1,
        draft: "",
        nextInput: draft,
      };
    }
    const nextCursor = cursor + 1;
    return {
      changed: true,
      cursor: nextCursor,
      draft,
      nextInput: history[nextCursor],
    };
  }
  return { changed: false, cursor, draft, nextInput: currentInput };
}
