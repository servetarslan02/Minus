import React, { Suspense, lazy, useMemo, useState } from "react";
import { AppWindow, ChartColumn, Code2, Columns2, Eye, FileDiff, FileDown, Images, ListTree, PanelRight, Shapes, Table2, TextWrap, Workflow } from "lucide-react";
import CodeView from "../chat/messages/CodeView.jsx";
import { CsvBlock } from "../markdown/DataTableCard.jsx";
import { PanelButton } from "../drawers/SidePanel.jsx";
import { CompareView, Gallery, Picture } from "./ImageView.jsx";
import MediaCard, { ActButton, CopyButton, Fold, FoldRow, MediaState } from "./MediaCard.jsx";
import WebFrame from "./WebFrame.jsx";
import { svgImage } from "../../utils/chat/safeHtml.js";
import { saveAs } from "../../utils/files/clipboard.js";
import { detectPrismLang } from "../../utils/chat/codeTheme.js";
import { parseChart } from "../../utils/chat/chart.js";
import { readDiff, readImageList } from "../../utils/chat/codeBlocks.js";
import { basenameOf } from "../../utils/files/media.js";

const MermaidBlock = lazy(() => import("../markdown/MermaidBlock.jsx"));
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

const SaveText = ({ text, type, name }) => <ActButton icon={FileDown} label="Dosya olarak indir" done="İndirildi" fail="İndirilemedi" run={() => saveAs(new Blob([text], { type: `${type};charset=utf-8` }), name)} />;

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
          <SaveText text={text} type="text/html" name="sayfa.html" />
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
          <SaveText text={text} type="image/svg+xml" name="cizim.svg" />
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

function CodeBody({ text, lang, theme, onPreview, open = false }) {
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
    if (items.length >= 2) return <>{lang === "compare" && items.length === 2 ? <CompareView items={items} /> : <Gallery items={items} />}</>;
  }
  const body =
    lang === "csv" || lang === "tsv" ? <Csv text={text} lang={lang} theme={theme} />
      : lang === "html" || lang === "htm" ? <Html text={text} lang={lang} theme={theme} onPreview={onPreview} />
        : lang === "svg" ? <Svg text={text} theme={theme} onPreview={onPreview} />
          : lang === "diff" || lang === "patch" ? <Diff text={text} theme={theme} />
            : lang === "json" && !open ? <Json text={text} theme={theme} />
              : <Code text={text} lang={lang} theme={theme} />;
  return <div className="media-block">{body}</div>;
}

const ROWS = { mermaid: ["Diyagram", Workflow], chart: ["Grafik", ChartColumn], svg: ["Çizim", Shapes], csv: ["Tablo", Table2], tsv: ["Tablo", Table2], html: ["Web sayfası", AppWindow], htm: ["Web sayfası", AppWindow], diff: ["Değişiklik", FileDiff], patch: ["Değişiklik", FileDiff], compare: ["Karşılaştırma", Columns2], gallery: ["Galeri", Images] };

/** Kapalı blok: grafiğin başlığı, değişen dosyanın adı ya da kodun dili ile satır sayısı. */
function CodeRow({ text, lang }) {
  const lines = text.split("\n").length;
  const [verb, icon] = ROWS[lang] || ["Kod", Code2];
  const images = lang === "compare" || lang === "gallery" ? readImageList(text) : [];
  if (images.length > 1) return <FoldRow icon={icon} verb={verb} name={images.slice(0, 3).map((it) => it.alt || basenameOf(it.path)).join(", ")} meta={`${images.length} resim`} />;
  if (lang === "diff" || lang === "patch") {
    const d = readDiff(text);
    return <FoldRow icon={icon} verb={verb} name={d.file.split(/[\\/]/).pop()} meta={<><span className="text-[var(--diff-add-text)]">+{d.added}</span> <span className="text-[var(--diff-del-text)]">−{d.removed}</span></>} />;
  }
  const name = lang === "chart" ? parseChart(text).title : lang === "html" || lang === "htm" ? /<title[^>]*>([^<]+)/i.exec(text)?.[1].trim() : ROWS[lang] ? "" : NAMES[lang] || lang || "Metin";
  return <FoldRow icon={icon} verb={verb} name={name || ""} meta={["chart", "mermaid", "svg"].includes(lang) ? "" : `${lines.toLocaleString("tr-TR")} satır`} />;
}

/**
 * ``` ile yazılan her blok. `open`: blok henüz yazılıyor; çizilen türler bitmeden çizilmez, yazılan metin akar.
 */
const CodeCard = React.memo(function CodeCard(props) {
  const { text, lang, open } = props;
  if (lang === "math") return <CodeBody {...props} />;
  return <Fold what={open ? "" : `${lang}\n${text}`} row={<CodeRow text={text} lang={lang} />}><CodeBody {...props} /></Fold>;
});

export default CodeCard;
