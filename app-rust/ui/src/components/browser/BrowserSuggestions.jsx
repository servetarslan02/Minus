import { Star } from 'lucide-react';
import { SiteIcon } from './BrowserStart.jsx';
import { getFaviconUrl } from './browserTabs.jsx';

// Adres çubuğu önerileri.
export function BrowserSuggestions({ suggestions, handleNavigate }) {
  return (
    <>
      {suggestions.length > 0 && (
        <ul className="browser-suggestions">
          {suggestions.map((s) => (
            <li key={s.url}>
              <button type="button" tabIndex={-1} onMouseDown={(e) => { e.preventDefault(); handleNavigate(null, s.url); }}>
                {s.bm ? <Star className="w-3.5 h-3.5 shrink-0 fill-current text-[var(--warning)]" aria-hidden="true" /> : <SiteIcon src={getFaviconUrl(s.url)} className="w-3.5 h-3.5" />}
                <span className="truncate text-[var(--text-primary)]">{s.title}</span>
                <span className="truncate ml-auto max-w-[45%] text-[12.5px] text-[var(--text-muted)]">{s.url.replace(/^https?:\/\/(www\.)?/, "")}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
