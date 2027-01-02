import React, { Suspense, createContext, lazy, useContext, useMemo } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import { Image, Images } from "lucide-react";
import CodeCard from "../media/CodeCard.jsx";
import { Gallery, Picture, RemoteImage } from "../media/ImageView.jsx";
import LocalFile, { FileLink } from "../media/LocalFile.jsx";
import { Fold, FoldRow } from "../media/MediaCard.jsx";
import { localLinkPath, prepareMarkdown } from "../../utils/chat/markdownPrep.js";
import { basenameOf, decodePath, detectMediaKind, isRemote } from "../../utils/files/media.js";
import { markdownUrlTransform } from "../../utils/chat/safeHtml.js";

const MathView = lazy(() => import("../media/MathView.jsx"));

const REMARK_PLUGINS = [remarkGfm, [remarkMath, { singleDollarTextMath: false }]];

const textOf = (node) => (node.type === "text" ? node.value : (node.children || []).map(textOf).join(""));

function Media({ src, alt = "", theme }) {
  if (!src) return <span className="text-[var(--text-muted)]">{alt || "Adresi olmayan resim"}</span>;
  if (/^data:image\//i.test(src)) return <Fold what={src} row={<FoldRow icon={Image} verb="Resim" name={alt} />}><Picture card src={src} name={alt || "Resim"} /></Fold>;
  const path = decodePath(src);
  if (isRemote(path)) {
    const { kind } = detectMediaKind(path);
    return kind === "image" || kind === "unknown" ? <Fold what={src} row={<FoldRow icon={Image} verb="Resim" name={alt || path} meta="internetten" />}><RemoteImage src={src} alt={alt} /></Fold> : <a href={src} target="_blank" rel="noopener noreferrer">{alt || path}</a>;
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

const Writing = createContext(false); // blok hâlâ yazılıyor mu

/** Yazım bitince aynı öğe sürer; yeniden kurulsaydı kapatılan kutu açılır, çalan kayıt baştan başlardı. */
const Block = (props) => <CodeCard {...props} open={useContext(Writing)} />;

function makeComponents(theme, onPreview) {
  return {
    pre({ node }) {
      const code = node.children.find((c) => c.tagName === "code");
      const lang = /language-([^\s]+)/.exec((code?.properties?.className || []).join(" "))?.[1]?.toLowerCase() || "";
      return <Block text={textOf(code || node).replace(/\n$/, "")} lang={lang} theme={theme} onPreview={onPreview} />;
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
      if (items) return <Fold what={items.map((it) => it.path).join("\n")} row={<FoldRow icon={Images} verb="Galeri" name={items.slice(0, 3).map((it) => it.alt || basenameOf(it.path)).join(", ")} meta={`${items.length} resim`} />}><Gallery items={items} /></Fold>;
      // Tek başına duran kartın boşluğu kendisindedir.
      if (node.children.length === 1 && node.children[0].tagName === "img") return children;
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
  const components = useMemo(() => makeComponents(theme, onPreview), [theme, onPreview]);
  return (
    <div className="prose-minus">
      {blocks.map((text, i) => <Writing.Provider key={i} value={open && i === blocks.length - 1}><Part text={text} components={components} /></Writing.Provider>)}
    </div>
  );
}

export default React.memo(MarkdownBlock);
