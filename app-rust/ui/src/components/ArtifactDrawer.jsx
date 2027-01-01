import React, { Suspense, lazy, useEffect, useMemo, useRef, useState } from "react";
import { Check, Copy, RotateCcw } from "lucide-react";
import { Tabs } from "radix-ui";
import CodeView from "./chat/CodeView.jsx";
import SidePanel, { PanelButton } from "./SidePanel.jsx";
import { detectPrismLang } from "../utils/codeTheme.js";
import { injectSrcDocCsp } from "../utils/safeHtml.js";

const MermaidBlock = lazy(() => import("./MermaidBlock.jsx"));

const LANG_NAMES = { html: "HTML", svg: "SVG", mermaid: "Mermaid" };

function buildSrcDoc(lang, code, theme) {
  const isDark = theme !== "light";
  const bg = isDark ? "#121216" : "#fafaf7";
  const fg = isDark ? "#f3f3f6" : "#18181b";

  if (lang === "svg") {
    return injectSrcDocCsp(`<!doctype html><html><head><meta charset="utf-8"><style>
      html,body{margin:0;height:100%;display:flex;align-items:center;justify-content:center;background:${bg};color:${fg};font-family:system-ui,sans-serif;overflow:auto;}
      svg{max-width:96%;max-height:96%;height:auto;}
    </style></head><body>${code}</body></html>`);
  }

  if (lang === "mermaid") {
    return "";
  }

  const trimmed = String(code || "").trimStart().toLowerCase();
  if (trimmed.startsWith("<!doctype") || trimmed.startsWith("<html")) {
    return injectSrcDocCsp(code);
  }
  return injectSrcDocCsp(`<!doctype html><html><head><meta charset="utf-8"><style>
    html,body{margin:0;padding:16px;min-height:100%;box-sizing:border-box;background:${bg};color:${fg};font-family:system-ui,sans-serif;}
  </style></head><body>${code}</body></html>`);
}

export default function ArtifactDrawer({ artifact, theme = "dark", width, onWidthWanted, onClose }) {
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

  if (!artifact) return null;
  const source = String(artifact.code || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
  return (
    <Tabs.Root value={mode} onValueChange={setMode} className="contents">
      <SidePanel
        testId="artifact-panel"
        title="Önizleme"
        meta={<span>{LANG_NAMES[artifact.lang] || artifact.lang}</span>}
        width={width}
        onWidthWanted={onWidthWanted}
        storageKey="minus_artifact_width_v1"
        onClose={onClose}
        closeLabel="Önizlemeyi kapat (Esc)"
        toolbar={
          <>
            <Tabs.List aria-label="Görünüm" className="panel-tabs">
              <Tabs.Trigger value="preview">Görünüm</Tabs.Trigger>
              <Tabs.Trigger value="source">Kod</Tabs.Trigger>
            </Tabs.List>
            <span className="ml-auto flex items-center gap-0.5">
              {mode === "preview" && <PanelButton icon={RotateCcw} label="Yeniden yükle" iconClassName="!w-3.5 !h-3.5" onClick={() => setReloadKey((k) => k + 1)} />}
              <PanelButton icon={copied ? Check : Copy} label={copied ? "Kopyalandı" : "Kodu kopyala"} iconClassName="!w-3.5 !h-3.5" onClick={copyCode} />
            </span>
          </>
        }
      >
        <Tabs.Content value="preview" tabIndex={-1} className="flex-1 min-h-0 overflow-hidden outline-none">
          {artifact.lang === "mermaid" ? (
            <div className="w-full h-full overflow-auto p-4">
              <Suspense fallback={<p className="text-[12.5px] text-[var(--text-muted)]">Çizim yükleniyor…</p>}>
                <MermaidBlock key={`mermaid-${reloadKey}`} code={artifact.code} />
              </Suspense>
            </div>
          ) : (
            <iframe
              key={`${artifact.lang}-${reloadKey}`}
              title="Kod önizlemesi"
              sandbox={artifact.lang === "svg" ? "" : "allow-scripts"}
              srcDoc={srcDoc}
              className="w-full h-full border-0 bg-transparent"
            />
          )}
        </Tabs.Content>
        <Tabs.Content value="source" tabIndex={-1} className="flex-1 min-h-0 overflow-auto outline-none bg-[var(--bg-code)]">
          <CodeView rows={source.split("\n").map((text, i) => ({ num: i + 1, text }))} lang={detectPrismLang(artifact.lang)} theme={theme} limit={2000} />
        </Tabs.Content>
      </SidePanel>
    </Tabs.Root>
  );
}
