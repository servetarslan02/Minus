export function getAuthHeaders() {
  try {
    const key = localStorage.getItem("minus_api_key");
    return key ? { "x-api-key": key } : {};
  } catch {
    return {};
  }
}

export async function api(url, opts = {}) {
  const res = await fetch(url, {
    ...opts,
    headers: {
      "Content-Type": "application/json",
      ...getAuthHeaders(),
      ...(opts.headers || {}),
    },
  });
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

export function fmtDate(iso) {
  if (!iso) return "—";
  return String(iso).replace("T", " ").slice(0, 16);
}

export function fmtCtx(n) {
  const v = Number(n || 0);
  if (v >= 1024) return `${Math.round(v / 1024)}K`;
  return String(v);
}
