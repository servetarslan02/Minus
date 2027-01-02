// Tarayıcı sekmesi: simge, arama motoru ve adres denetimi.
import { Loader2 } from "lucide-react";
import { SiteIcon } from "./BrowserStart.jsx";

export const ENGINES = [
  { id: "ddg", title: "DuckDuckGo" },
  { id: "google", title: "Google" },
  { id: "github", title: "GitHub" },
  { id: "youtube", title: "YouTube" },
];

function isPrivateOrLocalHost(host) {
  const h = String(host || "").toLowerCase().replace(/^\[|\]$/g, "");
  if (!h || !h.includes(".")) return true;
  if (h === "localhost" || h.endsWith(".localhost") || h.endsWith(".local") || h.endsWith(".internal") || h.endsWith(".lan")) {
    return true;
  }
  if (h === "::1" || h.startsWith("fe80:") || h.startsWith("fc") || h.startsWith("fd")) return true;
  const ipv4 = h.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (ipv4) {
    const [, a, b] = ipv4.map(Number);
    if (a === 10 || a === 127 || a === 0) return true;
    if (a === 192 && b === 168) return true;
    if (a === 169 && b === 254) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
  }
  return false;
}

/** Sitenin kendi simgesi; gezilen adresler simge için üçüncü bir hizmete gönderilmez. */
export function getFaviconUrl(url) {
  try {
    const u = new URL(url);
    return /^https?:$/.test(u.protocol) && !isPrivateOrLocalHost(u.hostname) ? `${u.origin}/favicon.ico` : "";
  } catch {
    return "";
  }
}

export const isHome = (url) => !url || url.includes("/browser-home");

export function TabIcon({ tab }) {
  if (tab.loading) return <Loader2 className="w-3.5 h-3.5 shrink-0 animate-spin text-[var(--live)]" />;
  return <SiteIcon src={isHome(tab.url) ? "" : getFaviconUrl(tab.url)} className="w-3.5 h-3.5" />;
}
