import React, { useEffect, useId, useRef, useState } from "react";
import { Check, Code2, Copy, GitBranch } from "lucide-react";
import { Highlight } from "prism-react-renderer";
import { getVsCodeChrome } from "../utils/codeTheme.js";

let mermaidReady = null;
async function getMermaid() {
  if (!mermaidReady) {
    mermaidReady = import("mermaid")
      .then((mod) => {
        const m = mod.default || mod;
        m.initialize({
          startOnLoad: false,
          theme: "dark",
          securityLevel: "strict",
          fontFamily: "Inter, system-ui, sans-serif",
        });
        return m;
      })
      .catch((err) => {
        mermaidReady = null;
        throw err;
      });
  }
  return mermaidReady;
}

export default function MermaidBlock({ code }) {
  const reactId = useId().replace(/[^a-zA-Z0-9]/g, "");
  const [svg, setSvg] = useState("");
  const [err, setErr] = useState("");
  const [showCode, setShowCode] = useState(false);
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef(null);

  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const m = await getMermaid();
        const { svg: out } = await m.render(`mmd_${reactId}_${Date.now()}`, String(code || "").trim());
        if (!cancelled) {
          setSvg(out);
          setErr("");
        }
      } catch (e) {
        if (!cancelled) {
          setErr(e?.message || "Mermaid diyagramı çizilemedi");
          setSvg("");
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [code, reactId]);

  const copyCode = async () => {
    try {
      await navigator.clipboard.writeText(code || "");
      setCopied(true);
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => setCopied(false), 1500);
    } catch {}
  };

  const vs = getVsCodeChrome("dark");
  const normalizedCode = String(code || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
  const lineCount = normalizedCode ? normalizedCode.split("\n").length : 0;

  const renderHighlightedCode = () => (
    <Highlight theme={vs.prismTheme} code={normalizedCode} language="markdown">
      {({ tokens, getTokenProps }) => (
        <div className="py-2 font-mono text-[11.5px] leading-[1.6] overflow-x-auto bg-[#1e1e1e]">
          {tokens.map((lineToks, li) => (
            <div key={li} className={`flex px-2 ${vs.rowHoverCls}`}>
              <span className={vs.gutterCls}>{li + 1}</span>
              <span className="whitespace-pre">
                {lineToks.map((tok, ti) => (
                  <span key={ti} {...getTokenProps({ token: tok })} />
                ))}
              </span>
            </div>
          ))}
        </div>
      )}
    </Highlight>
  );

  return (
    <div
      className="my-3 rounded-xl border border-[#333333] bg-[#1e1e1e] overflow-hidden shadow-md"
      data-testid="mermaid-diagram-card"
    >
      <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-[#2d2d2d] bg-[#252526] text-[11px] font-mono">
        <span className="inline-flex items-center gap-1.5 text-[#4ec9b0]">
          <GitBranch className="w-3.5 h-3.5" /> Mermaid Diyagramı
          <span className="text-[10.5px] text-[#858585]">· {lineCount} satır</span>
        </span>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => setShowCode((v) => !v)}
            className="px-2 py-0.5 rounded-lg border border-white/10 bg-white/5 text-[10.5px] text-[#cccccc] hover:text-white inline-flex items-center gap-1 cursor-pointer"
          >
            <Code2 className="w-3 h-3" /> {showCode ? "Diyagram" : "Kod"}
          </button>
          <button
            type="button"
            onClick={copyCode}
            className="px-2 py-0.5 rounded-lg border border-white/10 bg-white/5 text-[10.5px] text-[#cccccc] hover:text-white inline-flex items-center gap-1 cursor-pointer"
          >
            {copied ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
            {copied ? "Kopyalandı" : "Kopyala"}
          </button>
        </div>
      </div>

      {showCode ? (
        renderHighlightedCode()
      ) : err ? (
        <div className="bg-[#1e1e1e]">
          <div className="px-3 py-2 text-xs font-mono text-[#f48771] border-b border-rose-500/25 bg-rose-500/[0.08]">
            {err}
          </div>
          {renderHighlightedCode()}
        </div>
      ) : svg ? (
        <div
          className="p-4 overflow-x-auto flex justify-center bg-[#1e1e1e] [&>svg]:max-w-full [&>svg]:h-auto"
          dangerouslySetInnerHTML={{ __html: svg }}
        />
      ) : (
        <div className="p-6 text-center text-xs font-mono text-[#4ec9b0]">Diyagram çiziliyor…</div>
      )}
    </div>
  );
}
