import React, { useEffect, useMemo, useRef, useState } from "react";
import { X, Copy, Check, RotateCcw, Code2, Eye } from "lucide-react";
import { AnimatePresence, motion } from "framer-motion";
import { Highlight } from "prism-react-renderer";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";
import { detectPrismLang, getVsCodeChrome } from "../utils/codeTheme.js";

function buildSrcDoc(lang, code, theme) {
  const isDark = theme !== "light";
  const bg = isDark ? "#121216" : "#fafaf7";
  const fg = isDark ? "#f3f3f6" : "#18181b";

  if (lang === "svg") {
    return `<!doctype html><html><head><meta charset="utf-8"><style>
      html,body{margin:0;height:100%;display:flex;align-items:center;justify-content:center;background:${bg};color:${fg};font-family:system-ui,sans-serif;overflow:auto;}
      svg{max-width:96%;max-height:96%;height:auto;}
    </style></head><body>${code}</body></html>`;
  }

  if (lang === "mermaid") {
    const escaped = code
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
    return `<!doctype html><html><head><meta charset="utf-8"><style>
      html,body{margin:0;padding:20px;min-height:100%;background:${bg};color:${fg};font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;}
      .err{color:#fca5a5;font-family:monospace;font-size:12px;white-space:pre-wrap;max-width:90%;}
    </style></head><body><pre class="mermaid">${escaped}</pre>
    <script type="module">
      try {
        const mod = await import("https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs");
        mod.default.initialize({ startOnLoad: true, theme: "${isDark ? "dark" : "default"}" });
        await mod.default.run();
      } catch (e) {
        document.body.innerHTML = '<div class="err">Mermaid çevrimiçi modülü yüklenemedi (çevrimdışı olabilirsiniz).\\nKaynak sekmesinden diyagram kodunu görebilirsiniz.</div>';
      }
    </script></body></html>`;
  }

  const trimmed = String(code || "").trimStart().toLowerCase();
  if (trimmed.startsWith("<!doctype") || trimmed.startsWith("<html")) {
    return code;
  }
  return `<!doctype html><html><head><meta charset="utf-8"><style>
    html,body{margin:0;padding:16px;min-height:100%;box-sizing:border-box;background:${bg};color:${fg};font-family:system-ui,sans-serif;}
  </style></head><body>${code}</body></html>`;
}

export default function ArtifactDrawer({ artifact, theme = "dark", onClose }) {
  const [mode, setMode] = useState("preview");
  const [reloadKey, setReloadKey] = useState(0);
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef(null);

  useEffect(() => {
    if (artifact) setMode("preview");
  }, [artifact]);

  useEffect(() => {
    if (!artifact) return;
    const onKey = (e) => {
      if (e.key === "Escape") onClose?.();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [artifact, onClose]);

  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  const srcDoc = useMemo(() => {
    if (!artifact) return "";
    return buildSrcDoc(artifact.lang, artifact.code, theme);
  }, [artifact, theme]);

  const copyCode = async () => {
    if (!artifact?.code) return;
    try {
      await navigator.clipboard.writeText(artifact.code);
      setCopied(true);
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => setCopied(false), 1400);
    } catch {}
  };

  return (
    <AnimatePresence>
      {artifact && (
        <motion.div
          key="artifact-backdrop"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          onClick={onClose}
          className="fixed inset-0 z-[85] bg-black/45 backdrop-blur-sm flex justify-end"
        >
          <motion.aside
            key="artifact-drawer"
            initial={{ x: "100%" }}
            animate={{ x: 0 }}
            exit={{ x: "100%" }}
            transition={SPRING_SNAPPY}
            onClick={(e) => e.stopPropagation()}
            className="glass-modal w-full max-w-[680px] h-full flex flex-col border-l border-[var(--border)] shadow-2xl"
          >
            <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
              <div className="flex items-center gap-2 min-w-0">
                <span className="px-2 py-0.5 rounded-md text-[10.5px] font-mono font-semibold uppercase bg-[var(--accent-soft)] text-[var(--accent-text)] border border-[var(--accent-border)]">
                  {artifact.lang}
                </span>
                <span className="text-xs font-semibold truncate text-[var(--text-primary)]">
                  Canlı Önizleme
                </span>
                <span className="text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
                  · {(() => {
                    const norm = String(artifact.code || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
                    return norm ? norm.split("\n").length : 0;
                  })()} satır
                </span>
              </div>
              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  onClick={() => setMode("preview")}
                  className={`h-7 px-2.5 rounded-lg inline-flex items-center gap-1 text-[11px] font-medium cursor-pointer ${
                    mode === "preview"
                      ? "glass-btn-accent"
                      : "glass-btn text-[var(--text-secondary)]"
                  }`}
                >
                  <Eye className="w-3 h-3" />
                  Önizleme
                </button>
                <button
                  type="button"
                  onClick={() => setMode("source")}
                  className={`h-7 px-2.5 rounded-lg inline-flex items-center gap-1 text-[11px] font-medium cursor-pointer ${
                    mode === "source"
                      ? "glass-btn-accent"
                      : "glass-btn text-[var(--text-secondary)]"
                  }`}
                >
                  <Code2 className="w-3 h-3" />
                  Kaynak
                </button>
                {mode === "preview" && (
                  <button
                    type="button"
                    onClick={() => setReloadKey((k) => k + 1)}
                    className="glass-btn w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                    title="Yeniden yükle"
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                  </button>
                )}
                <button
                  type="button"
                  onClick={copyCode}
                  className="glass-btn w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                  title="Kodu kopyala"
                >
                  {copied ? (
                    <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
                  ) : (
                    <Copy className="w-3.5 h-3.5" />
                  )}
                </button>
                <button
                  type="button"
                  onClick={onClose}
                  className="glass-btn w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                  title="Kapat (Esc)"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <div className="flex-1 min-h-0 overflow-hidden bg-[var(--bg-canvas)]">
              {mode === "preview" ? (
                <iframe
                  key={reloadKey}
                  title="Minus Artifact Önizleme"
                  sandbox="allow-scripts"
                  srcDoc={srcDoc}
                  className="w-full h-full border-0 bg-transparent"
                />
              ) : (() => {
                const vs = getVsCodeChrome(theme);
                const normalized = String(artifact.code || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
                const prismLang = detectPrismLang(artifact.lang);
                return (
                  <div className={`w-full h-full overflow-auto py-3 font-mono text-[12px] leading-[1.65] ${vs.bodyBgCls}`}>
                    <Highlight theme={vs.prismTheme} code={normalized} language={prismLang}>
                      {({ tokens, getTokenProps }) => (
                        <div>
                          {tokens.map((lineTokens, li) => (
                            <div key={li} className={`flex px-2 ${vs.rowHoverCls}`}>
                              <span className={vs.gutterCls}>{li + 1}</span>
                              <span className="whitespace-pre">
                                {lineTokens.map((tok, ti) => (
                                  <span key={ti} {...getTokenProps({ token: tok })} />
                                ))}
                              </span>
                            </div>
                          ))}
                        </div>
                      )}
                    </Highlight>
                  </div>
                );
              })()}
            </div>
          </motion.aside>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
