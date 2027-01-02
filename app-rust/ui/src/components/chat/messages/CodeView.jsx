import React from "react";
import { Highlight } from "prism-react-renderer";
import { getVsCodeChrome } from "../../../utils/chat/codeTheme.js";

// Çok uzun metni renklendirmek arayüzü dondurur; düz yazı olarak gösterilir.
const MAX_HIGHLIGHT_CHARS = 200_000;

const Caret = () => <span className="code-caret" aria-hidden="true" />;

/**
 * Sohbetteki ve sağ paneldeki bütün kod ve fark görünümü. `rows`: `{ text, num?, type?: "add" | "del" | "ctx" | "wait" }`.
 * `limit` aşılınca baştaki satırlar gösterilir, canlı yazımda (`live`) sondakiler.
 */
const CodeView = React.memo(function CodeView({ rows, lang, theme, live = false, limit = 160, wrap = false, signs = false }) {
  const [all, setAll] = React.useState(false);
  const shown = all || rows.length <= limit ? rows : live ? rows.slice(-limit) : rows.slice(0, limit);
  const code = React.useMemo(() => shown.map((r) => r.text).join("\n"), [shown]);
  const numbered = rows.some((r) => r.num != null);
  const digits = numbered ? String(rows.reduce((max, r) => Math.max(max, r.num || 0), 0)).length : 0;
  const plain = !lang || lang === "plain" || code.length > MAX_HIGHLIGHT_CHARS;

  const line = (row, i, body) => (
    <div key={i} className="code-row" data-type={row.type}>
      {numbered && <span className="code-num" style={{ width: `${digits + 1}ch` }}>{row.num ?? ""}</span>}
      {signs && <span className="code-sign">{row.type === "add" ? "+" : row.type === "del" ? "−" : ""}</span>}
      <span className={wrap ? "code-text code-wrap" : "code-text"}>
        {body}
        {live && i === shown.length - 1 && <Caret />}
      </span>
    </div>
  );

  return (
    <div className="code-view">
      {live && shown.length < rows.length && <div className="code-more">Önceki {(rows.length - shown.length).toLocaleString("tr-TR")} satır yazıldı</div>}
      <div className={wrap ? "code-rows" : "code-rows code-rows-wide"}>
        {plain ? (
          shown.map((row, i) => line(row, i, row.text || " "))
        ) : (
          <Highlight theme={getVsCodeChrome(theme).prismTheme} code={code} language={lang}>
            {({ tokens, getTokenProps }) =>
              shown.map((row, i) =>
                line(row, i, row.text ? (tokens[i] || []).map((tok, ti) => <span key={ti} {...getTokenProps({ token: tok })} />) : " ")
              )
            }
          </Highlight>
        )}
      </div>
      {!live && rows.length > limit && (
        <button type="button" onClick={() => setAll((v) => !v)} className="code-more code-more-btn">
          {all ? "Daralt" : `${(rows.length - limit).toLocaleString("tr-TR")} satır daha göster`}
        </button>
      )}
    </div>
  );
});

export default CodeView;
