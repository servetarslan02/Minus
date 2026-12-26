import React, { useEffect, useId, useState } from "react";
import { Check, Code2, Copy, GitBranch } from "lucide-react";

let mermaidReady = null;
async function getMermaid() {
  if (!mermaidReady) {
    mermaidReady = import("mermaid").then((mod) => {
      const m = mod.default || mod;
      m.initialize({
        startOnLoad: false,
        theme: "dark",
        securityLevel: "strict",
        fontFamily: "Inter, system-ui, sans-serif",
      });
      return m;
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
      setTimeout(() => setCopied(false), 1500);
    } catch {}
  };

  return (
    <div
      className="my-3 rounded-2xl border border-[var(--border-strong)] bg-[#0b1020]/95 overflow-hidden shadow-md"
      data-testid="mermaid-diagram-card"
    >
      <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-white/10 bg-white/[0.03] text-[11px] font-mono">
        <span className="inline-flex items-center gap-1.5 text-cyan-300">
          <GitBranch className="w-3.5 h-3.5" /> Mermaid Diyagramı
        </span>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => setShowCode((v) => !v)}
            className="px-2 py-0.5 rounded-lg border border-white/10 bg-white/5 text-[10.5px] text-[var(--text-secondary)] hover:text-white inline-flex items-center gap-1 cursor-pointer"
          >
            <Code2 className="w-3 h-3" /> {showCode ? "Diyagram" : "Kod"}
          </button>
          <button
            type="button"
            onClick={copyCode}
            className="px-2 py-0.5 rounded-lg border border-white/10 bg-white/5 text-[10.5px] text-[var(--text-secondary)] hover:text-white inline-flex items-center gap-1 cursor-pointer"
          >
            {copied ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
            {copied ? "Kopyalandı" : "Kopyala"}
          </button>
        </div>
      </div>

      {showCode ? (
        <pre className="p-3 text-xs font-mono text-slate-300 overflow-x-auto">{code}</pre>
      ) : err ? (
        <div className="p-3 text-xs font-mono text-amber-300">
          <div>{err}</div>
          <pre className="mt-2 text-[11px] text-slate-400 overflow-x-auto">{code}</pre>
        </div>
      ) : svg ? (
        <div
          className="p-4 overflow-x-auto flex justify-center bg-[#0d1326] [&>svg]:max-w-full [&>svg]:h-auto"
          dangerouslySetInnerHTML={{ __html: svg }}
        />
      ) : (
        <div className="p-6 text-center text-xs font-mono text-cyan-300">Diyagram çiziliyor…</div>
      )}
    </div>
  );
}
