import React, { useEffect, useMemo, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Highlight, themes } from "prism-react-renderer";
import { Check, Copy, Eye, Terminal } from "lucide-react";

const REMARK_PLUGINS = [remarkGfm];

const LANG_ALIASES = {
  py: "python",
  js: "javascript",
  ts: "typescript",
  sh: "bash",
  shell: "bash",
  ps1: "powershell",
  pwsh: "powershell",
  yml: "yaml",
  md: "markdown",
  txt: "text",
};

const PREVIEWABLE_LANGS = new Set(["html", "htm", "svg", "mermaid"]);

const CodeBlock = React.memo(function CodeBlock({ inline, className, children, theme = "dark", onPreview, ...props }) {
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef(null);
  const text = String(children).replace(/\n$/, "");
  const match = /language-([\w+-]+)/.exec(className || "");
  const rawLang = match ? match[1].toLowerCase() : "";
  const lang = LANG_ALIASES[rawLang] || rawLang || "text";
  const canPreview = Boolean(onPreview && PREVIEWABLE_LANGS.has(rawLang));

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

  const prismTheme = theme === "light" ? themes.github : themes.vsDark;

  return (
    <div className="glass-code-block my-3.5 w-full min-w-0 max-w-full rounded-2xl overflow-hidden">
      <div className="glass-code-header flex items-center justify-between px-3.5 py-2 text-[11.5px] text-[var(--text-secondary)]">
        <span className="font-mono flex items-center gap-2">
          <span className="w-5 h-5 rounded-md bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)]">
            <Terminal className="w-3 h-3" />
          </span>
          <span className="text-[11px] font-semibold tracking-wide uppercase text-[var(--text-secondary)]">
            {rawLang || "code"}
          </span>
        </span>
        <div className="flex items-center gap-1.5">
          {canPreview && (
            <button
              type="button"
              onClick={() => onPreview({ lang: rawLang === "htm" ? "html" : rawLang, code: text })}
              className="glass-btn-accent inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-medium cursor-pointer"
              title="Canlı önizleme çekmecesinde aç"
            >
              <Eye className="w-3 h-3" />
              <span>Önizle</span>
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
      <div className="w-full overflow-x-auto">
        <Highlight theme={prismTheme} code={text} language={lang}>
          {({ style, tokens, getLineProps, getTokenProps }) => (
            <pre
              style={{ ...style, background: "transparent", margin: 0 }}
              className="p-4 text-[13px] leading-relaxed font-mono min-w-0"
            >
              {tokens.map((line, i) => (
                <div key={i} {...getLineProps({ line })}>
                  {line.map((token, key) => (
                    <span key={key} {...getTokenProps({ token })} />
                  ))}
                </div>
              ))}
            </pre>
          )}
        </Highlight>
      </div>
    </div>
  );
});

function resolveMarkdownImageSrc(rawSrc) {
  const src = String(rawSrc || "").trim();
  if (!src) return "";
  if (/^(https?:|data:|blob:|\/)/i.test(src)) return src;
  return `/api/local-image?path=${encodeURIComponent(src)}`;
}

const InlineImage = React.memo(function InlineImage({ src, alt }) {
  const [zoomed, setZoomed] = useState(false);
  const [failed, setFailed] = useState(false);
  const resolved = resolveMarkdownImageSrc(src);

  useEffect(() => {
    if (!zoomed) return;
    const onKey = (e) => {
      if (e.key === "Escape") setZoomed(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [zoomed]);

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
      img: ({ src, alt }) => <InlineImage src={src} alt={alt} />,
      a: ({ href, children, ...props }) => (
        <a
          href={href}
          target="_blank"
          rel="noopener noreferrer"
          className="text-[var(--accent-text)] underline underline-offset-2 hover:opacity-80 transition"
          {...props}
        >
          {children}
        </a>
      ),
    }),
    [theme, onPreview]
  );

  return (
    <div className="prose-minus">
      <ReactMarkdown remarkPlugins={REMARK_PLUGINS} components={components}>
        {content}
      </ReactMarkdown>
    </div>
  );
}

export default React.memo(MarkdownBlock);
