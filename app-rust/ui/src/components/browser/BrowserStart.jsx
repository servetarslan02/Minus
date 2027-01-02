import React, { useRef, useState } from "react";
import { Globe, Search, X } from "lucide-react";

const QUICK = [
  { title: "Google", url: "https://www.google.com" },
  { title: "GitHub", url: "https://github.com" },
  { title: "YouTube", url: "https://www.youtube.com" },
  { title: "DuckDuckGo", url: "https://duckduckgo.com" },
];

const shortUrl = (url) => String(url || "").replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "");

/** Sitenin kendi simgesi, yoksa küre. */
export function SiteIcon({ src, className = "w-4 h-4" }) {
  const [failed, setFailed] = useState("");
  if (src && failed !== src) return <img src={src} alt="" referrerPolicy="no-referrer" className={`site-icon ${className} shrink-0`} onError={() => setFailed(src)} />;
  return <Globe className={`${className} shrink-0 text-[var(--text-muted)]`} aria-hidden="true" />;
}

/** Yeni sekme ekranı. Arayüzün parçasıdır; temayı, yer imlerini ve arama motorunu doğrudan kullanır. */
export default function BrowserStart({ engines, engine, onEngine, bookmarks, history, iconOf, onOpen, onRemoveBookmark, onClearHistory }) {
  const [text, setText] = useState("");
  const input = useRef(null);
  const current = engines.find((e) => e.id === engine) || engines[0];
  const sites = bookmarks.length > 0 ? bookmarks : QUICK;
  return (
    <div className="bstart" data-testid="browser-start">
      <form
        className="bstart-search"
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) onOpen(text);
        }}
        onClick={() => input.current?.focus()}
      >
        <Search className="w-[18px] h-[18px] shrink-0" aria-hidden="true" />
        <input ref={input} value={text} onChange={(e) => setText(e.target.value)} spellCheck={false} aria-label="Ara ya da adres yaz" placeholder={`${current.title} ile ara ya da adres yaz`} />
      </form>
      <div role="radiogroup" aria-label="Arama motoru" className="bstart-engines">
        {engines.map((e) => (
          <button key={e.id} type="button" role="radio" aria-checked={e.id === current.id} onClick={() => onEngine(e.id)}>{e.title}</button>
        ))}
      </div>

      <section>
        <h3>{bookmarks.length > 0 ? "Yer imleri" : "Hızlı erişim"}</h3>
        <ul className="bstart-sites">
          {sites.map((s) => (
            <li key={s.url}>
              <button type="button" title={s.url} onClick={() => onOpen(s.url)}>
                <SiteIcon src={iconOf(s.url)} />
                <span>{s.title || shortUrl(s.url)}</span>
              </button>
              {bookmarks.length > 0 && (
                <button type="button" className="bstart-remove" aria-label={`${s.title || s.url} yer imini kaldır`} title="Yer imini kaldır" onClick={() => onRemoveBookmark(s.url)}><X className="w-3.5 h-3.5" aria-hidden="true" /></button>
              )}
            </li>
          ))}
        </ul>
      </section>

      {history.length > 0 && (
        <section>
          <h3>Son gezilenler <button type="button" onClick={onClearHistory}>Temizle</button></h3>
          <ul className="bstart-history">
            {history.slice(0, 8).map((h) => (
              <li key={h.url}>
                <button type="button" title={h.url} onClick={() => onOpen(h.url)}>
                  <SiteIcon src={iconOf(h.url)} />
                  <span>{h.title || shortUrl(h.url)}</span>
                  <small>{shortUrl(h.url)}</small>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
