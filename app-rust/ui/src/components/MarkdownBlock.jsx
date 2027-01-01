import React, { Suspense, lazy, useMemo } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import CodeCard from "./media/CodeCard.jsx";
import { Gallery, Picture, RemoteImage } from "./media/ImageView.jsx";
import LocalFile, { FileLink } from "./media/LocalFile.jsx";
import { localLinkPath, prepareMarkdown } from "../utils/markdownPrep.js";
import { decodePath, detectMediaKind, isRemote } from "../utils/media.js";
import { markdownUrlTransform } from "../utils/safeHtml.js";

const MathView = lazy(() => import("./media/MathView.jsx"));

const REMARK_PLUGINS = [remarkGfm, [remarkMath, { singleDollarTextMath: false }]];

const textOf = (node) => (node.type === "text" ? node.value : (node.children || []).map(textOf).join(""));

function Media({ src, alt = "", theme }) {
  if (!src) return <span className="text-[var(--text-muted)]">{alt || "Adresi olmayan resim"}</span>;
  if (/^data:image\//i.test(src)) return <Picture src={src} name={alt || "Resim"} caption={alt} />;
  const path = decodePath(src);
  if (isRemote(path)) {
    const { kind } = detectMediaKind(path);
    return kind === "image" || kind === "unknown" ? <RemoteImage src={src} alt={alt} /> : <a href={src} target="_blank" rel="noopener noreferrer">{alt || path}</a>;
  }
  return <LocalFile path={path} alt={alt} theme={theme} />;
}

/** Yalnız resimlerden oluşan paragraf: yan yana gösterilecek yerel resimler. */
function galleryItems(node) {
  const kids = node.children.filter((c) => !(c.type === "text" && !c.value.trim()) && c.tagName !== "br");
  if (kids.length < 2 || !kids.every((c) => c.tagName === "img")) return null;
  const items = kids.map((c) => ({ path: decodePath(c.properties.src), alt: c.properties.alt || "" }));
  return items.every((it) => it.path && !isRemote(it.path) && !/^data:/i.test(it.path) && detectMediaKind(it.path).kind === "image") ? items : null;
}

function makeComponents(theme, onPreview, open) {
  return {
    pre({ node }) {
      const code = node.children.find((c) => c.tagName === "code");
      const lang = /language-([^\s]+)/.exec((code?.properties?.className || []).join(" "))?.[1]?.toLowerCase() || "";
      return <CodeCard text={textOf(code || node).replace(/\n$/, "")} lang={lang} theme={theme} onPreview={onPreview} open={open} />;
    },
    code({ node, className, children }) {
      if (/\bmath-inline\b/.test(className || "")) {
        const tex = textOf(node);
        return <Suspense fallback={<span className="math-wait">{tex}</span>}><MathView tex={tex} /></Suspense>;
      }
      return <code>{children}</code>;
    },
    img: ({ src, alt }) => <Media src={src} alt={alt} theme={theme} />,
    p({ node, children }) {
      const items = galleryItems(node);
      if (items) return <Gallery items={items} />;
      // İçinde kart olan paragraf <p> olamaz: tarayıcı kartı paragrafın dışına atar.
      return node.children.some((c) => c.tagName === "img") ? <div className="prose-p">{children}</div> : <p>{children}</p>;
    },
    table: ({ children }) => <div className="prose-table" tabIndex={0} role="region" aria-label="Tablo"><table>{children}</table></div>,
    a({ href, children }) {
      const path = localLinkPath(href);
      if (path) return <FileLink path={path}>{children}</FileLink>;
      return href ? <a href={href} target="_blank" rel="noopener noreferrer">{children}</a> : <span>{children}</span>;
    },
  };
}

const Part = React.memo(function Part({ text, components }) {
  return <ReactMarkdown remarkPlugins={REMARK_PLUGINS} urlTransform={markdownUrlTransform} components={components}>{text}</ReactMarkdown>;
});

/** Modelin yazdığı Markdown. Metin parça parça çizilir; yazım sürerken yalnız son parça yenilenir. */
function MarkdownBlock({ content, theme = "dark", onPreview }) {
  const { blocks, open } = useMemo(() => prepareMarkdown(content), [content]);
  const done = useMemo(() => makeComponents(theme, onPreview, false), [theme, onPreview]);
  const writing = useMemo(() => makeComponents(theme, onPreview, true), [theme, onPreview]);
  return (
    <div className="prose-minus">
      {blocks.map((text, i) => <Part key={i} text={text} components={open && i === blocks.length - 1 ? writing : done} />)}
    </div>
  );
}

export default React.memo(MarkdownBlock);
