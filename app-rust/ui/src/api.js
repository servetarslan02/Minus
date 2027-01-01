import { promptAction } from "./utils/confirmDialog.js";
import { takeKeyFromLink } from "./utils/remoteAccess.js";

try {
  if (typeof window !== "undefined") takeKeyFromLink(window.location, window.history, localStorage);
} catch {}

export function getAuthHeaders() {
  let key = "";
  try {
    if (typeof localStorage !== "undefined") {
      key = localStorage.getItem("minus_api_key") || "";
    }
  } catch {}
  if (!key) {
    try {
      if (typeof sessionStorage !== "undefined") {
        key = sessionStorage.getItem("minus_api_key") || "";
      }
    } catch {}
  }
  return key ? { "x-api-key": key } : {};
}

function buildRequestSignal(userSignal, timeoutMs = 30000) {
  if (typeof AbortSignal === "undefined") return { signal: userSignal, cleanup: () => {} };
  const hasTimeout = typeof AbortSignal.timeout === "function" && timeoutMs > 0;
  if (!hasTimeout) return { signal: userSignal, cleanup: () => {} };
  const timeoutSignal = AbortSignal.timeout(timeoutMs);
  if (!userSignal) return { signal: timeoutSignal, cleanup: () => {} };
  if (typeof AbortSignal.any === "function") {
    return { signal: AbortSignal.any([userSignal, timeoutSignal]), cleanup: () => {} };
  }
  if (typeof AbortController === "undefined") return { signal: userSignal, cleanup: () => {} };
  const ctrl = new AbortController();
  const onUserAbort = () => ctrl.abort(userSignal.reason);
  const onTimeoutAbort = () => ctrl.abort(timeoutSignal.reason);
  if (userSignal.aborted) ctrl.abort(userSignal.reason);
  else userSignal.addEventListener("abort", onUserAbort, { once: true });
  if (timeoutSignal.aborted) ctrl.abort(timeoutSignal.reason);
  else timeoutSignal.addEventListener("abort", onTimeoutAbort, { once: true });
  return {
    signal: ctrl.signal,
    cleanup: () => {
      userSignal.removeEventListener("abort", onUserAbort);
      timeoutSignal.removeEventListener("abort", onTimeoutAbort);
    },
  };
}

export async function api(url, opts = {}) {
  const { timeoutMs = 30000, _retriedAuth = false, ...fetchOpts } = opts;
  const isFormData = typeof FormData !== "undefined" && fetchOpts.body instanceof FormData;
  const hasJsonBody = fetchOpts.body !== undefined && fetchOpts.body !== null && !isFormData;
  const { signal, cleanup } = buildRequestSignal(fetchOpts.signal, timeoutMs);

  let res;
  try {
    res = await fetch(url, {
      ...fetchOpts,
      signal,
      headers: {
        ...(hasJsonBody ? { "Content-Type": "application/json" } : {}),
        ...getAuthHeaders(),
        ...fetchOpts.headers,
      },
    });
  } finally {
    cleanup();
  }

  if (res.status === 401 && !_retriedAuth && typeof window !== "undefined") {
    const entered = await promptAction({
      title: "Erişim anahtarı gerekli",
      description: "Minus'a dışarıdan bağlanıyorsun. Ayarlar'daki Uzaktan erişim bölümünde üretilen anahtarı yaz.",
      placeholder: "Erişim anahtarı",
      confirmText: "Bağlan",
      inputType: "password",
    });
    if (entered && entered.trim()) {
      try {
        if (typeof localStorage !== "undefined") {
          localStorage.setItem("minus_api_key", entered.trim());
        }
      } catch {}
      return api(url, { ...opts, _retriedAuth: true });
    }
  }

  const text = await res.text();
  let data = {};
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      data = { raw: text };
    }
  }
  if (!res.ok) {
    const fallback = text ? text.trim().slice(0, 200) : `HTTP ${res.status}`;
    throw new Error(data.error || data.message || fallback);
  }
  return data;
}

export async function apiOk(url, opts = {}) {
  const data = await api(url, opts);
  if (data && data.ok === false) {
    throw new Error(data.error || data.message || "İşlem başarısız");
  }
  return data;
}

export function fmtCtx(n) {
  const v = Number(n || 0);
  if (v >= 1024) return `${Math.round(v / 1024)}K`;
  return String(v);
}
