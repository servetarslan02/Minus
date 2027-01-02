import React, { useEffect, useState } from "react";
import { Highlight } from "prism-react-renderer";
import { classifyTerminalLine, getVsCodeChrome } from "../../utils/chat/codeTheme.js";

function readDocTheme() {
  if (typeof document === "undefined") return "dark";
  return document.documentElement.getAttribute("data-theme") === "light" ? "light" : "dark";
}

/**
 * VS Code Dark+/Light+ tarzı satır numaralı ve renklendirilmiş çıktı/kod kutusu (Studio v4 panelleri için).
 */
export default function VsCodeOutputBox({
  text = "",
  language = "terminal",
  label = "",
  maxHeightClass = "max-h-48",
  minHeightClass = "",
  theme,
}) {
  const [docTheme, setDocTheme] = useState(readDocTheme);

  useEffect(() => {
    if (theme || typeof document === "undefined" || typeof MutationObserver === "undefined") return;
    setDocTheme(readDocTheme());
    const obs = new MutationObserver(() => setDocTheme(readDocTheme()));
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => obs.disconnect();
  }, [theme]);

  const [expanded, setExpanded] = useState(false);
  const effectiveTheme = theme || docTheme;
  const vs = getVsCodeChrome(effectiveTheme);
  const normalized = String(text || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
  const lines = normalized ? normalized.split("\n") : [];
  const MAX_PREVIEW_LINES = 250;
  const isTruncated = !expanded && lines.length > MAX_PREVIEW_LINES;
  const visibleLines = isTruncated ? lines.slice(0, MAX_PREVIEW_LINES) : lines;
  const visibleText = isTruncated ? visibleLines.join("\n") : normalized;
  const usePrism = language && language !== "terminal" && language !== "plain";

  return (
    <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] overflow-hidden font-mono text-[11.5px]">
      {(label || lines.length > 0) && (
        <div className="h-8 px-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 font-sans text-[11.5px] text-[var(--text-secondary)]">
          <span className="truncate">{label || (usePrism ? language.toUpperCase() : "Çıktı")}</span>
          <div className="flex items-center gap-2 shrink-0">
            <span className={`text-[11px] ${vs.mutedCls}`}>{lines.length} satır</span>
            {lines.length > MAX_PREVIEW_LINES && (
              <button
                type="button"
                onClick={() => setExpanded((v) => !v)}
                className="text-[11px] underline hover:opacity-80 cursor-pointer"
              >
                {expanded ? "Daralt" : `Tümünü göster (${lines.length})`}
              </button>
            )}
          </div>
        </div>
      )}
      {lines.length === 0 ? (
        <div className={`px-3 py-2 text-[11px] italic ${vs.mutedCls} ${minHeightClass}`}>(boş)</div>
      ) : usePrism ? (
        <Highlight theme={vs.prismTheme} code={visibleText} language={language}>
          {({ tokens, getTokenProps }) => (
            <div className={`py-1.5 leading-[1.6] overflow-auto ${maxHeightClass} ${minHeightClass}`}>
              {tokens.map((lineToks, li) => (
                <div key={li} className={`flex px-2 ${vs.rowHoverCls}`}>
                  <span className={vs.gutterCls}>{li + 1}</span>
                  <span className="whitespace-pre-wrap break-words">
                    {lineToks.map((tok, ti) => (
                      <span key={ti} {...getTokenProps({ token: tok })} />
                    ))}
                  </span>
                </div>
              ))}
            </div>
          )}
        </Highlight>
      ) : (
        <div className={`py-1.5 leading-[1.6] overflow-auto ${maxHeightClass} ${minHeightClass}`}>
          {visibleLines.map((ln, li) => (
            <div key={li} className={`flex px-2 ${vs.rowHoverCls}`}>
              <span className={vs.gutterCls}>{li + 1}</span>
              <span className={`whitespace-pre-wrap break-words ${classifyTerminalLine(ln, vs.isLight)}`}>
                {ln || " "}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
