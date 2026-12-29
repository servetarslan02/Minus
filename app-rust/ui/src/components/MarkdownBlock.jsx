import React, { Suspense, lazy, useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Highlight, themes } from "prism-react-renderer";
import { Check, Code2, Copy, ExternalLink, Eye, FileAudio, FileText, FileVideo, Table2, Terminal } from "lucide-react";
import { getAuthHeaders } from "../api.js";
import { detectMediaKind, basenameOf } from "./MediaViewerPage.jsx";
import DataTableCard from "./DataTableCard.jsx";

const Model3DViewer = lazy(() => import("./Model3DViewer.jsx"));
const MermaidBlock = lazy(() => import("./MermaidBlock.jsx"));

const REMARK_PLUGINS = [remarkGfm];

const LANG_ALIASES = {
  py: "python",
  js: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  ts: "typescript",
  rs: "rust",
  cs: "csharp",
  "c++": "cpp",
  sh: "bash",
  shell: "bash",
  ps1: "powershell",
  pwsh: "powershell",
  yml: "yaml",
  md: "markdown",
  htm: "markup",
  html: "markup",
  xml: "markup",
  svg: "markup",
  txt: "text",
};

const PREVIEWABLE_LANGS = new Set(["html", "htm", "svg", "mermaid"]);

const CodeBlock = React.memo(function CodeBlock({ inline, className, children, theme = "dark", onPreview, ...props }) {
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef(null);
  const text = String(children).replace(/\n$/, "");
  const match = /language-([\w+-]+)/.exec(className || "");
  const rawLang = match ? match[1].toLowerCase() : "";
  const [inlineMode, setInlineMode] = useState(() =>
    rawLang === "html" || rawLang === "htm" ? "code" : "preview"
  );
  const lang = LANG_ALIASES[rawLang] || rawLang || "text";
  const canPreview = Boolean(onPreview && PREVIEWABLE_LANGS.has(rawLang));
  const isInlineWeb = rawLang === "html" || rawLang === "htm" || rawLang === "svg";
  const isInlineCsv = rawLang === "csv";
  const isDiff = rawLang === "diff";

  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  if (inline || (!match && !text.includes("\n"))) {
    return (
      <code
        className="px-1.5 py-0.5 rounded-md bg-[var(--accent-soft)]/70 border border-[var(--accent-border)]/60 text-[var(--text-primary)] font-mono text-[0.85em]"
        {...props}
      >
        {children}
      </code>
    );
  }

  if (rawLang === "mermaid") {
    return (
      <Suspense
        fallback={
          <div className="my-3 p-4 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] text-xs font-mono text-[var(--accent-text)]">
            Mermaid diyagramı çiziliyor…
          </div>
        }
      >
        <MermaidBlock code={text} />
      </Suspense>
    );
  }

  if (isInlineCsv && inlineMode === "preview") {
    return (
      <div className="my-3">
        <div className="flex justify-end mb-1">
          <button
            type="button"
            onClick={() => setInlineMode("code")}
            className="h-7 px-2.5 rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[10.5px] font-mono text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer transition"
          >
            <Code2 className="w-3 h-3" /> Ham CSV
          </button>
        </div>
        <DataTableCard rawText={text} fileName="veri.csv" ext="csv" />
      </div>
    );
  }

  const inlineSrcDoc = isInlineWeb
    ? rawLang === "svg"
      ? `<!doctype html><html><body style="margin:0;display:flex;align-items:center;justify-content:center;min-height:100vh;background:#0b1020;overflow:auto;padding:12px;">${text}</body></html>`
      : text
    : "";

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      try {
        const ta = document.createElement("textarea");
        ta.value = text;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        document.execCommand("copy");
        ta.remove();
      } catch {}
    }
    setCopied(true);
    clearTimeout(copyTimerRef.current);
    copyTimerRef.current = setTimeout(() => setCopied(false), 1500);
  };

  const isLight = theme === "light";
  const prismTheme = isLight ? themes.vsLight : themes.vsDark;
  const lineCount = text ? text.split("\n").length : 0;

  return (
    <div
      className={`my-3.5 w-full min-w-0 max-w-full rounded-2xl overflow-hidden border shadow-sm ${
        isLight
          ? "bg-[#ffffff] border-[#e1e4e8]"
          : "bg-[#1e1e1e] border-[#333333]"
      }`}
    >
      <div
        className={`flex items-center justify-between px-3.5 py-2 text-[11.5px] border-b ${
          isLight
            ? "bg-[#f3f3f3] border-[#e1e4e8] text-[#424242]"
            : "bg-[#252526] border-[#2d2d2d] text-[#cccccc]"
        }`}
      >
        <span className="font-mono flex items-center gap-2">
          <span className="w-5 h-5 rounded-md bg-[#007acc]/20 border border-[#007acc]/40 flex items-center justify-center text-[#3794ff]">
            <Terminal className="w-3 h-3" />
          </span>
          <span className="text-[11px] font-semibold tracking-wide uppercase">
            {rawLang || "code"}
          </span>
          <span className={`text-[10.5px] px-1.5 py-0.5 rounded ${
            isLight ? "bg-black/[0.06] text-[#616161]" : "bg-white/[0.06] text-[#9cdcfe]"
          }`}>
            {lineCount} satır
          </span>
        </span>
        <div className="flex items-center gap-1.5">
          {isInlineWeb && (
            <button
              type="button"
              onClick={() => setInlineMode((m) => (m === "preview" ? "code" : "preview"))}
              className="glass-btn inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              {inlineMode === "preview" ? <Code2 className="w-3 h-3" /> : <Eye className="w-3 h-3" />}
              <span>{inlineMode === "preview" ? "Kod" : "Canlı"}</span>
            </button>
          )}
          {isInlineCsv && (
            <button
              type="button"
              onClick={() => setInlineMode("preview")}
              className="glass-btn inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <Table2 className="w-3 h-3" />
              <span>Tablo</span>
            </button>
          )}
          {canPreview && (
            <button
              type="button"
              onClick={() => onPreview({ lang: rawLang === "htm" ? "html" : rawLang, code: text })}
              className="glass-btn-accent inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium cursor-pointer"
              title="Canlı önizleme çekmecesinde aç"
            >
              <Eye className="w-3 h-3" />
              <span>Panel</span>
            </button>
          )}
          <button
            type="button"
            onClick={copy}
            className="glass-btn inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            {copied ? (
              <>
                <Check className="w-3 h-3 text-[var(--success-text)]" />
                <span className="text-[var(--success-text)]">Kopyalandı</span>
              </>
            ) : (
              <>
                <Copy className="w-3 h-3" />
                <span>Kopyala</span>
              </>
            )}
          </button>
        </div>
      </div>
      {isInlineWeb && inlineMode === "preview" ? (
        <div className="w-full bg-black/28 backdrop-blur-md" data-testid="inline-web-preview">
          <iframe
            srcDoc={inlineSrcDoc}
            title={`Canlı ${rawLang.toUpperCase()} önizleme`}
            sandbox={rawLang === "svg" ? "" : "allow-scripts"}
            className="w-full h-[300px] border-0 bg-white/95"
          />
        </div>
      ) : isDiff ? (
        <div className="w-full overflow-x-auto p-3 font-mono text-[12px] leading-relaxed" data-testid="code-diff-view">
          {text.split("\n").map((line, i) => {
            const cls =
              line.startsWith("+") && !line.startsWith("+++")
                ? "bg-[var(--success-soft)] text-[var(--success-text)] px-2 rounded"
                : line.startsWith("-") && !line.startsWith("---")
                ? "bg-[var(--danger-soft)] text-[var(--danger-text)] px-2 rounded"
                : line.startsWith("@@")
                ? "text-[var(--accent-text)] px-2"
                : "text-[var(--text-secondary)] px-2";
            return (
              <div key={i} className={`whitespace-pre ${cls}`}>
                {line || " "}
              </div>
            );
          })}
        </div>
      ) : (
        <div className={`w-full overflow-x-auto ${isLight ? "bg-[#ffffff]" : "bg-[#1e1e1e]"}`}>
          <Highlight theme={prismTheme} code={text} language={lang}>
            {({ style, tokens, getLineProps, getTokenProps }) => (
              <pre
                style={{ ...style, background: "transparent", margin: 0 }}
                className="py-3 px-1.5 text-[12.5px] leading-[1.65] font-mono min-w-0"
              >
                {tokens.map((line, i) => {
                  const lp = getLineProps({ line });
                  return (
                    <div
                      key={i}
                      {...lp}
                      className={`${lp.className || ""} flex px-1.5 rounded ${
                        isLight ? "hover:bg-black/[0.03]" : "hover:bg-[#2a2d2e]"
                      }`}
                    >
                      <span
                        className={`w-10 pr-3 mr-3 text-right select-none text-[11px] border-r shrink-0 ${
                          isLight
                            ? "text-[#6e7681] border-[#e1e4e8]"
                            : "text-[#858585] border-[#2d2d2d]"
                        }`}
                      >
                        {i + 1}
                      </span>
                      <span className="whitespace-pre flex-1">
                        {line.map((token, key) => (
                          <span key={key} {...getTokenProps({ token })} />
                        ))}
                      </span>
                    </div>
                  );
                })}
              </pre>
            )}
          </Highlight>
        </div>
      )}
    </div>
  );
});

function decodeSafe(raw) {
  const s = String(raw || "").trim();
  if (!s) return "";
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

function markdownUrlTransform(url, key) {
  const s = String(url || "").trim();
  if (!s) return "";
  if (key === "src" || key === "href") {
    if (/^(https?:|blob:|\/|#)/i.test(s)) return s;
    if (key === "src" && /^data:image\//i.test(s)) return s;
    if (/^(file:|[a-zA-Z]:(?:[\\/]|%5c|%2f))/i.test(s)) return s;
    if (!/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(s)) return s;
    if (/^(mailto|tel):/i.test(s)) return s;
    return "";
  }
  if (/^(javascript|vbscript|data):/i.test(s)) return "";
  return s;
}

function resolveLocalMediaUrl(rawSrc, kind) {
  const src = String(rawSrc || "").trim();
  if (!src) return "";
  if (/^(https?:|data:|blob:|\/)/i.test(src)) return src;
  const decoded = decodeSafe(src);
  if (kind === "image") {
    return `/api/local-image?path=${encodeURIComponent(decoded)}`;
  }
  return `/api/local-media?path=${encodeURIComponent(decoded)}`;
}

function openMediaInRightBrowser(rawSrc) {
  const decoded = decodeSafe(rawSrc);
  if (!decoded) return;
  const viewerUrl = `${window.location.origin}/?media_viewer=${encodeURIComponent(decoded)}`;
  window.dispatchEvent(new CustomEvent("minus:open-browser", { detail: { url: viewerUrl } }));
  fetch("/api/browser/native/action", {
    method: "POST",
    headers: { "Content-Type": "application/json", ...getAuthHeaders() },
    body: JSON.stringify({ action: "navigate", url: viewerUrl }),
  }).catch(() => {});
}

const InlineMedia = React.memo(function InlineMedia({ src, alt }) {
  const [zoomed, setZoomed] = useState(false);
  const [failed, setFailed] = useState(false);
  const decoded = decodeSafe(src);
  const { kind, ext } = detectMediaKind(decoded);
  const fileName = alt || basenameOf(decoded) || "medya";
  const resolved = resolveLocalMediaUrl(src, kind === "unknown" ? "image" : kind);

  useEffect(() => {
    if (!zoomed) return;
    const onKey = (e) => {
      if (e.key === "Escape") setZoomed(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [zoomed]);

  if (kind === "3d" && resolved) {
    return (
      <Suspense
        fallback={
          <div className="my-3 h-[320px] rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] flex items-center justify-center text-xs font-mono text-[var(--accent-text)]">
            3B görüntüleyici yükleniyor…
          </div>
        }
      >
        <Model3DViewer
          mediaUrl={resolved}
          rawPath={decoded}
          fileName={fileName}
          ext={ext}
          onOpenInBrowser={() => openMediaInRightBrowser(src)}
        />
      </Suspense>
    );
  }

  if (kind === "table" && resolved) {
    return (
      <DataTableCard
        mediaUrl={resolved}
        rawPath={decoded}
        fileName={fileName}
        ext={ext}
        onOpenInBrowser={() => openMediaInRightBrowser(src)}
      />
    );
  }

  if (kind === "audio" && resolved) {
    return (
      <div
        className="my-3 w-full max-w-[520px] rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-canvas)]/80 p-3 shadow-sm"
        data-testid="inline-audio-card"
      >
        <div className="flex items-center justify-between gap-2 mb-2 text-xs font-mono">
          <span className="inline-flex items-center gap-1.5 min-w-0 text-[var(--success-text)]">
            <FileAudio className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{fileName}</span>
            <span className="uppercase text-[10px] text-[var(--text-muted)]">.{ext}</span>
          </span>
          <button
            type="button"
            onClick={() => openMediaInRightBrowser(src)}
            className="h-7 px-2 rounded-lg border border-[var(--border)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[10.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer shrink-0 transition"
          >
            <ExternalLink className="w-3 h-3" /> Tarayıcı
          </button>
        </div>
        <audio src={resolved} controls className="w-full h-9" />
      </div>
    );
  }

  if (kind === "video" && resolved) {
    return (
      <div
        className="my-3 w-full max-w-[640px] rounded-2xl border border-[var(--border-strong)] bg-black/90 overflow-hidden shadow-md"
        data-testid="inline-video-card"
      >
        <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-white/10 bg-white/[0.04] text-xs font-mono">
          <span className="inline-flex items-center gap-1.5 min-w-0 text-violet-300">
            <FileVideo className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{fileName}</span>
            <span className="uppercase text-[10px] text-slate-400">.{ext}</span>
          </span>
          <button
            type="button"
            onClick={() => openMediaInRightBrowser(src)}
            className="h-7 px-2 rounded-lg border border-white/15 bg-white/10 text-[10.5px] text-slate-200 hover:text-white hover:bg-white/15 inline-flex items-center gap-1 cursor-pointer shrink-0 transition"
          >
            <ExternalLink className="w-3 h-3" /> Tarayıcı
          </button>
        </div>
        <video src={resolved} controls playsInline className="w-full max-h-[420px] bg-black" />
      </div>
    );
  }

  if (kind === "pdf" && resolved) {
    return (
      <div
        className="my-3 w-full max-w-[720px] rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-canvas)]/90 overflow-hidden shadow-md"
        data-testid="inline-pdf-card"
      >
        <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] text-xs font-mono">
          <span className="inline-flex items-center gap-1.5 min-w-0 text-[var(--danger-text)]">
            <FileText className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{fileName}</span>
            <span className="uppercase text-[10px] text-[var(--text-muted)]">.pdf</span>
          </span>
          <button
            type="button"
            onClick={() => openMediaInRightBrowser(src)}
            className="h-7 px-2 rounded-lg border border-[var(--border)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)] text-[10.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer shrink-0 transition"
          >
            <ExternalLink className="w-3 h-3" /> Tarayıcı
          </button>
        </div>
        <iframe src={resolved} title={fileName} referrerPolicy="no-referrer" className="w-full h-[440px] border-0 bg-white" />
      </div>
    );
  }

  if (!resolved || failed) {
    return (
      <span className="inline-flex items-center gap-1.5 px-2 py-1 my-1 rounded-lg text-xs font-mono bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] text-[var(--text-muted)]">
        Görsel yüklenemedi: {alt || src}
      </span>
    );
  }

  return (
    <>
      <figure className="my-3 inline-block max-w-full">
        <img
          src={resolved}
          alt={alt || "Görsel önizleme"}
          loading="lazy"
          onClick={() => setZoomed(true)}
          onError={() => setFailed(true)}
          className="max-h-[420px] max-w-full rounded-xl border border-[var(--border-subtle)] object-contain cursor-zoom-in hover:opacity-95 transition bg-black/15"
          title="Büyütmek için tıkla"
        />
        {alt && (
          <figcaption className="mt-1.5 text-[11px] text-[var(--text-muted)] font-mono truncate max-w-[480px]">
            {alt}
          </figcaption>
        )}
      </figure>
      {zoomed && (
        <div
          onClick={() => setZoomed(false)}
          className="fixed inset-0 z-[100] bg-black/80 backdrop-blur-sm flex items-center justify-center p-6 cursor-zoom-out"
        >
          <img
            src={resolved}
            alt={alt || "Görsel önizleme"}
            className="max-h-[90vh] max-w-[92vw] rounded-2xl shadow-2xl object-contain"
          />
        </div>
      )}
    </>
  );
});

function MarkdownBlock({ content, theme = "dark", onPreview }) {
  const components = useMemo(
    () => ({
      code: (props) => <CodeBlock {...props} theme={theme} onPreview={onPreview} />,
      img: ({ src, alt }) => <InlineMedia src={src} alt={alt} />,
      a: ({ href, children, ...props }) => {
        const decodedHref = decodeSafe(href);
        const isExternalHttp = /^https?:\/\//i.test(String(href || "").trim());
        const { kind } = detectMediaKind(decodedHref);
        if (!isExternalHttp && ["3d", "audio", "video", "pdf", "table"].includes(kind)) {
          const label = typeof children === "string" ? children : basenameOf(decodedHref);
          return <InlineMedia src={href} alt={label} />;
        }
        return (
          <a
            href={href}
            target="_blank"
            rel="noopener noreferrer"
            className="text-[var(--accent-text)] underline underline-offset-2 hover:opacity-80 transition"
            {...props}
          >
            {children}
          </a>
        );
      },
    }),
    [theme, onPreview]
  );

  return (
    <div className="prose-minus">
      <ReactMarkdown
        remarkPlugins={REMARK_PLUGINS}
        urlTransform={markdownUrlTransform}
        components={components}
      >
        {content}
      </ReactMarkdown>
    </div>
  );
}

export default React.memo(MarkdownBlock);
