import React, { Suspense, lazy, useEffect, useMemo, useRef, useState } from "react";
import { AppWindow, Code2, Eye, FileDiff, ListTree, PanelRight, Shapes, TextWrap } from "lucide-react";
import CodeView from "../chat/CodeView.jsx";
import { CsvBlock } from "../DataTableCard.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { CompareView, Gallery, Picture } from "./ImageView.jsx";
import MediaCard, { CopyButton, MediaState } from "./MediaCard.jsx";
import { injectSrcDocCsp, svgImage } from "../../utils/safeHtml.js";
import { detectPrismLang } from "../../utils/codeTheme.js";
import { readDiff, readImageList } from "../../utils/codeBlocks.js";

const MermaidBlock = lazy(() => import("../MermaidBlock.jsx"));
const ChartBlock = lazy(() => import("./ChartBlock.jsx"));
const MathView = lazy(() => import("./MathView.jsx"));
const JsonTree = lazy(() => import("./JsonTree.jsx"));

const NAMES = {
  js: "JavaScript", javascript: "JavaScript", mjs: "JavaScript", jsx: "JSX", ts: "TypeScript", typescript: "TypeScript", tsx: "TSX", py: "Python", python: "Python", rs: "Rust", rust: "Rust", cs: "C#", csharp: "C#", cpp: "C++", "c++": "C++", c: "C", go: "Go", java: "Java", kotlin: "Kotlin",
  html: "HTML", htm: "HTML", css: "CSS", json: "JSON", yaml: "YAML", yml: "YAML", toml: "TOML", ini: "INI", xml: "XML", svg: "SVG", sql: "SQL", md: "Markdown", markdown: "Markdown", diff: "Değişiklik", patch: "Değişiklik", mermaid: "Mermaid", csv: "CSV", latex: "LaTeX", tex: "LaTeX",
  ps1: "PowerShell", powershell: "PowerShell", pwsh: "PowerShell", bash: "Bash", sh: "Bash", shell: "Komut", cmd: "Komut", bat: "Komut", php: "PHP", ruby: "Ruby", lua: "Lua", gdscript: "GDScript", dockerfile: "Dockerfile", txt: "Metin", text: "Metin",
};
const WRAPS = new Set(["", "txt", "text", "md", "markdown"]);

/** Kod bloğu. Kısa ve dilsiz metinde satır numarası gösterilmez. */
function Code({ text, lang, theme, extra, children, icon }) {
  const [wrap, setWrap] = useState(WRAPS.has(lang));
  const rows = useMemo(() => text.split("\n").map((line, i) => ({ num: i + 1, text: line })), [text]);
  const bare = !lang || WRAPS.has(lang) || rows.length < 4;
  return (
    <MediaCard
      icon={icon || Code2}
      name={NAMES[lang] || (lang ? lang : "Metin")}
      className="media-code"
      testId="code-card"
      actions={<>{extra}{rows.length > 1 && !children && <PanelButton icon={TextWrap} label={wrap ? "Uzun satırları kaydır" : "Uzun satırları sar"} active={wrap} iconClassName="!w-3.5 !h-3.5" onClick={() => setWrap((v) => !v)} />}<CopyButton text={text} /></>}
    >
      {children || <div className="media-code-body"><CodeView rows={bare ? rows.map((r) => ({ text: r.text })) : rows} lang={lang && !WRAPS.has(lang) ? detectPrismLang(lang) : "plain"} theme={theme} wrap={wrap} /></div>}
    </MediaCard>
  );
}

function Diff({ text, theme }) {
  const rows = useMemo(() => readDiff(text), [text]);
  const lang = rows.file ? detectPrismLang(rows.file) : "plain";
  return (
    <MediaCard
      icon={FileDiff}
      name={rows.file ? rows.file.split(/[\\/]/).pop() : "Değişiklik"}
      className="media-code"
      testId="code-diff-view"
      meta={<><span className="text-[var(--diff-add-text)]">+{rows.added}</span><span className="text-[var(--diff-del-text)]">−{rows.removed}</span></>}
      actions={<CopyButton text={text} />}
    >
      <div className="media-code-body"><CodeView rows={rows.lines} lang={lang} theme={theme} signs /></div>
    </MediaCard>
  );
}

/** Yazdığı sayfa, uygulamaya ve internete erişemeyen kapalı bir çerçevede çalışır; boyunu kendisi bildirir. */
function WebFrame({ html, theme }) {
  const frame = useRef(null);
  const [height, setHeight] = useState(260);
  const doc = useMemo(() => {
    const dark = theme !== "light";
    const page = /<html[\s>]|<!doctype/i.test(html) ? html : `<!doctype html><html><head><meta charset="utf-8"><style>html{color-scheme:${dark ? "dark" : "light"}}body{margin:0;padding:16px;font-family:system-ui,sans-serif;background:${dark ? "#101216" : "#ffffff"};color:${dark ? "#eceef2" : "#16161a"}}</style></head><body>${html}</body></html>`;
    return `${injectSrcDocCsp(page)}<script>(()=>{const tell=()=>parent.postMessage({minusHeight:Math.ceil(Math.max(document.body?document.body.scrollHeight:0,document.documentElement.getBoundingClientRect().height))},"*");new ResizeObserver(tell).observe(document.documentElement);addEventListener("load",tell);tell()})()</script>`;
  }, [html, theme]);
  useEffect(() => {
    const on = (e) => {
      const h = e.data?.minusHeight;
      if (e.source === frame.current?.contentWindow && Number.isFinite(h)) setHeight(Math.min(640, Math.max(80, h)));
    };
    window.addEventListener("message", on);
    return () => window.removeEventListener("message", on);
  }, []);
  return <iframe ref={frame} srcDoc={doc} title="Canlı önizleme" sandbox="allow-scripts" referrerPolicy="no-referrer" className="media-frame" style={{ height }} data-testid="inline-web-preview" />;
}

function Html({ text, lang, theme, onPreview }) {
  const [live, setLive] = useState(false);
  return (
    <Code
      text={text}
      lang={lang}
      theme={theme}
      icon={AppWindow}
      extra={
        <>
          <button type="button" className="ui-btn glass-btn" data-size="xs" aria-pressed={live} onClick={() => setLive((v) => !v)}>{live ? <Code2 className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}{live ? "Kod" : "Çalıştır"}</button>
          {onPreview && <PanelButton icon={PanelRight} label="Yan panelde aç" iconClassName="!w-3.5 !h-3.5" onClick={() => onPreview({ lang: "html", code: text })} />}
        </>
      }
    >
      {live && <WebFrame html={text} theme={theme} />}
    </Code>
  );
}

function Svg({ text, theme, onPreview }) {
  const [code, setCode] = useState(false);
  const image = useMemo(() => svgImage(text), [text]);
  const [bad, setBad] = useState(false);
  const show = image && !code && !bad;
  return (
    <Code
      text={text}
      lang="svg"
      theme={theme}
      icon={Shapes}
      extra={
        <>
          {image && !bad && <PanelButton icon={code ? Eye : Code2} label={code ? "Çizimi göster" : "Kodu göster"} iconClassName="!w-3.5 !h-3.5" onClick={() => setCode((v) => !v)} />}
          {onPreview && <PanelButton icon={PanelRight} label="Yan panelde aç" iconClassName="!w-3.5 !h-3.5" onClick={() => onPreview({ lang: "svg", code: text })} />}
        </>
      }
    >
      {show && <div className="media-canvas"><Picture src={image.src} name="Çizim" width={image.width} height={image.height} onError={() => setBad(true)} /></div>}
    </Code>
  );
}

function Json({ text, theme }) {
  const [tree, setTree] = useState(false);
  const data = useMemo(() => {
    if (text.length < 40 || text.length > 4_000_000) return null;
    try {
      const v = JSON.parse(text);
      return v && typeof v === "object" ? { v } : null;
    } catch {
      return null;
    }
  }, [text]);
  return (
    <Code text={text} lang="json" theme={theme} extra={data && <PanelButton icon={tree ? Code2 : ListTree} label={tree ? "Metni göster" : "Ağaç olarak göster"} iconClassName="!w-3.5 !h-3.5" onClick={() => setTree((v) => !v)} />}>
      {tree && <Suspense fallback={null}><JsonTree value={data.v} /></Suspense>}
    </Code>
  );
}

function Csv({ text, lang, theme }) {
  const [code, setCode] = useState(false);
  if (!code) return <CsvBlock text={text} onShowCode={() => setCode(true)} />;
  return <Code text={text} lang={lang} theme={theme} extra={<PanelButton icon={Eye} label="Tabloyu göster" iconClassName="!w-3.5 !h-3.5" onClick={() => setCode(false)} />} />;
}

const DRAWN = { mermaid: "Diyagram", chart: "Grafik", svg: "Çizim", csv: "Tablo", tsv: "Tablo" };

/**
 * ``` ile yazılan her blok. `open`: blok henüz yazılıyor; çizilen türler bitmeden çizilmez, yazılan metin akar.
 */
const CodeCard = React.memo(function CodeCard({ text, lang, theme, onPreview, open = false }) {
  if (open && DRAWN[lang]) {
    return (
      <div className="media-block">
        <MediaCard name={DRAWN[lang]} meta={<span>hazırlanıyor</span>} className="media-code" icon={Code2}>
          <div className="media-code-body media-drawing"><CodeView rows={text.split("\n").slice(-8).map((t) => ({ text: t }))} lang="plain" theme={theme} /></div>
        </MediaCard>
      </div>
    );
  }
  const wait = <div className="media-block"><MediaCard name={DRAWN[lang]}><MediaState busy title="Çiziliyor" style={{ height: 200 }} /></MediaCard></div>;
  if (lang === "mermaid") return <Suspense fallback={wait}><MermaidBlock code={text} theme={theme} onPreview={onPreview} /></Suspense>;
  if (lang === "chart") return <Suspense fallback={wait}><ChartBlock code={text} /></Suspense>;
  if (lang === "math") return <Suspense fallback={<div className="math-wait" data-block>{text}</div>}><MathView tex={text} block /></Suspense>;
  if (lang === "compare" || lang === "gallery") {
    const items = readImageList(text);
    if (items.length >= 2) return <div className="media-block">{lang === "compare" && items.length === 2 ? <CompareView items={items} /> : <Gallery items={items} />}</div>;
  }
  const body =
    lang === "csv" || lang === "tsv" ? <Csv text={text} lang={lang} theme={theme} />
      : lang === "html" || lang === "htm" ? <Html text={text} lang={lang} theme={theme} onPreview={onPreview} />
        : lang === "svg" ? <Svg text={text} theme={theme} onPreview={onPreview} />
          : lang === "diff" || lang === "patch" ? <Diff text={text} theme={theme} />
            : lang === "json" && !open ? <Json text={text} theme={theme} />
              : <Code text={text} lang={lang} theme={theme} />;
  return <div className="media-block">{body}</div>;
});

export default CodeCard;
