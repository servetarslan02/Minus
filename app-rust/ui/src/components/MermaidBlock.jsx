import React, { useEffect, useId, useRef, useState } from "react";
import { Check, Code2, Copy, GitBranch } from "lucide-react";
import { Highlight } from "prism-react-renderer";
import { getVsCodeChrome } from "../utils/codeTheme.js";
import { sanitizeMermaidSvg } from "../utils/safeHtml.js";

let mermaidReady = null;
let lastMermaidTheme = null;
let mermaidRenderSeq = 0;

function cleanupMermaidTempNodes(renderId) {
  if (typeof document === "undefined" || !renderId) return;
  for (const id of [renderId, `d${renderId}`]) {
    const el = document.getElementById(id);
    if (el && el.parentNode) {
      el.parentNode.removeChild(el);
    }
  }
}

function readDocTheme() {
  if (typeof document === "undefined") return "dark";
  return document.documentElement.getAttribute("data-theme") === "light" ? "light" : "dark";
}

async function getMermaid(uiTheme) {
  const targetTheme = uiTheme === "light" ? "default" : "dark";
  if (!mermaidReady) {
    mermaidReady = import("mermaid")
      .then((mod) => mod.default || mod)
      .catch((err) => {
        mermaidReady = null;
        throw err;
      });
  }
  const m = await mermaidReady;
  if (lastMermaidTheme !== targetTheme) {
    m.initialize({
      startOnLoad: false,
      theme: targetTheme,
      securityLevel: "strict",
      fontFamily: "Inter, system-ui, sans-serif",
    });
    lastMermaidTheme = targetTheme;
  }
  return m;
}

export default function MermaidBlock({ code, theme: themeProp }) {
  const reactId = useId().replace(/[^a-zA-Z0-9]/g, "");
  const [svg, setSvg] = useState("");
  const [err, setErr] = useState("");
  const [showCode, setShowCode] = useState(false);
  const [copied, setCopied] = useState(false);
  const [docTheme, setDocTheme] = useState(readDocTheme);
  const copyTimerRef = useRef(null);
  const uiTheme = themeProp || docTheme;
  const isLight = uiTheme === "light";

  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  useEffect(() => {
    if (themeProp || typeof document === "undefined" || typeof MutationObserver === "undefined") return;
    setDocTheme(readDocTheme());
    const obs = new MutationObserver(() => setDocTheme(readDocTheme()));
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => obs.disconnect();
  }, [themeProp]);

  useEffect(() => {
    let cancelled = false;
    const timer = setTimeout(async () => {
      mermaidRenderSeq += 1;
      const renderId = `mmd_${reactId}_${mermaidRenderSeq}`;
      try {
        const m = await getMermaid(uiTheme);
        const { svg: out } = await m.render(renderId, String(code || "").trim());
        if (!cancelled) {
          setSvg(sanitizeMermaidSvg(out));
          setErr("");
        }
      } catch (e) {
        cleanupMermaidTempNodes(renderId);
        if (!cancelled) {
          setErr(e?.message || "Mermaid diyagramı çizilemedi");
          setSvg("");
        }
      }
    }, 200);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [code, reactId, uiTheme]);

  const copyCode = async () => {
    try {
      await navigator.clipboard.writeText(code || "");
      setCopied(true);
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => setCopied(false), 1500);
    } catch {}
  };

  const vs = getVsCodeChrome(uiTheme);
  const normalizedCode = String(code || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
  const lineCount = normalizedCode ? normalizedCode.split("\n").length : 0;

  const renderHighlightedCode = () => (
    <Highlight theme={vs.prismTheme} code={normalizedCode} language="markdown">
      {({ tokens, getTokenProps }) => (
        <div className={`py-2 font-mono text-[11.5px] leading-[1.6] overflow-x-auto ${isLight ? "bg-[#ffffff]" : "bg-[#1e1e1e]"}`}>
          <div className="min-w-full w-max">
            {tokens.map((lineToks, li) => (
              <div key={li} className={`flex min-w-full pl-2 pr-4 ${vs.rowHoverCls}`}>
                <span className={vs.gutterCls}>{li + 1}</span>
                <span className="whitespace-pre">
                  {lineToks.map((tok, ti) => (
                    <span key={ti} {...getTokenProps({ token: tok })} />
                  ))}
                </span>
              </div>
            ))}
          </div>
        </div>
      )}
    </Highlight>
  );

  return (
    <div
      className={`my-3 rounded-xl border overflow-hidden shadow-md ${isLight ? "border-[#d8dee4] bg-[#ffffff]" : "border-[#333333] bg-[#1e1e1e]"}`}
      data-testid="mermaid-diagram-card"
    >
      <div className={`flex items-center justify-between gap-2 px-3 py-2 border-b text-[11px] font-mono ${isLight ? "border-[#e5e7eb] bg-[#f6f8fa]" : "border-[#2d2d2d] bg-[#252526]"}`}>
        <span className={`inline-flex items-center gap-1.5 ${isLight ? "text-[#0f766e]" : "text-[#4ec9b0]"}`}>
          <GitBranch className="w-3.5 h-3.5" /> Mermaid Diyagramı
          <span className={`text-[10.5px] ${isLight ? "text-[#6b7280]" : "text-[#858585]"}`}>· {lineCount} satır</span>
        </span>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => setShowCode((v) => !v)}
            className={`px-2 py-0.5 rounded-lg border text-[10.5px] inline-flex items-center gap-1 cursor-pointer ${isLight ? "border-black/10 bg-black/[0.04] text-[#374151] hover:text-black" : "border-white/10 bg-white/5 text-[#cccccc] hover:text-white"}`}
          >
            <Code2 className="w-3 h-3" /> {showCode ? "Diyagram" : "Kod"}
          </button>
          <button
            type="button"
            onClick={copyCode}
            className={`px-2 py-0.5 rounded-lg border text-[10.5px] inline-flex items-center gap-1 cursor-pointer ${isLight ? "border-black/10 bg-black/[0.04] text-[#374151] hover:text-black" : "border-white/10 bg-white/5 text-[#cccccc] hover:text-white"}`}
          >
            {copied ? <Check className="w-3 h-3 text-emerald-500" /> : <Copy className="w-3 h-3" />}
            {copied ? "Kopyalandı" : "Kopyala"}
          </button>
        </div>
      </div>

      {showCode ? (
        renderHighlightedCode()
      ) : err ? (
        <div className={isLight ? "bg-[#ffffff]" : "bg-[#1e1e1e]"}>
          <div className={`px-3 py-2 text-xs font-mono border-b border-rose-500/25 bg-rose-500/[0.08] ${isLight ? "text-rose-700" : "text-[#f48771]"}`}>
            {err}
          </div>
          {renderHighlightedCode()}
        </div>
      ) : svg ? (
        <div
          className={`p-4 overflow-x-auto flex justify-center [&>svg]:max-w-full [&>svg]:h-auto ${isLight ? "bg-[#ffffff]" : "bg-[#1e1e1e]"}`}
          dangerouslySetInnerHTML={{ __html: svg }}
        />
      ) : (
        <div className={`p-6 text-center text-xs font-mono ${isLight ? "text-[#0f766e]" : "text-[#4ec9b0]"}`}>Diyagram çiziliyor…</div>
      )}
    </div>
  );
}
