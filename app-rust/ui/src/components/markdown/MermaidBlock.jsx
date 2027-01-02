import React, { useEffect, useId, useRef, useState } from "react";
import { Code2, Eye, ImageDown, PanelRight, Workflow } from "lucide-react";
import CodeView from "../chat/messages/CodeView.jsx";
import { PanelButton } from "../drawers/SidePanel.jsx";
import Lightbox from "../media/Lightbox.jsx";
import MediaCard, { ActButton, CopyButton, MediaState } from "../media/MediaCard.jsx";
import { saveAs, svgToPng } from "../../utils/files/clipboard.js";
import { sanitizeMermaidSvg } from "../../utils/chat/safeHtml.js";

// Çizim dışarı aktarılınca da aynı ölçüde kalsın diye Windows'ta hep bulunan yazı tipi kullanılır.
const FONT = "'Segoe UI', system-ui, sans-serif";
const LOOK = {
  dark: { background: "#101216", primaryColor: "#1b2130", primaryBorderColor: "#4c6bb0", primaryTextColor: "#eceef2", secondaryColor: "#1d2420", secondaryBorderColor: "#3f7a63", tertiaryColor: "#23201a", tertiaryBorderColor: "#8a6a35", lineColor: "#7f8592", textColor: "#eceef2", mainBkg: "#1b2130", nodeBorder: "#4c6bb0", clusterBkg: "#14161b", clusterBorder: "#2c303a", edgeLabelBackground: "#101216", noteBkgColor: "#2a2516", noteBorderColor: "#8a6a35", noteTextColor: "#eceef2", actorBkg: "#1b2130", actorBorder: "#4c6bb0", activationBkgColor: "#2a3350" },
  light: { background: "#ffffff", primaryColor: "#eef2fd", primaryBorderColor: "#7f97e0", primaryTextColor: "#16161a", secondaryColor: "#e9f6f0", secondaryBorderColor: "#62ab8e", tertiaryColor: "#fbf3e2", tertiaryBorderColor: "#cda053", lineColor: "#63636e", textColor: "#16161a", mainBkg: "#eef2fd", nodeBorder: "#7f97e0", clusterBkg: "#f8f8f5", clusterBorder: "#dcdbd3", edgeLabelBackground: "#ffffff", noteBkgColor: "#fbf3e2", noteBorderColor: "#cda053", noteTextColor: "#16161a", actorBkg: "#eef2fd", actorBorder: "#7f97e0", activationBkgColor: "#d7e0fa" },
};

let engine = null;
let look = "";
let seq = 0;
let queue = Promise.resolve(); // Mermaid'in ayarı ortaktır; çizimler sırayla yapılır

async function draw(code, theme, id) {
  engine ??= import("mermaid").then((m) => m.default || m).catch((err) => {
    engine = null;
    throw err;
  });
  const mermaid = await engine;
  if (look !== theme) {
    mermaid.initialize({ startOnLoad: false, theme: "base", themeVariables: { ...LOOK[theme], darkMode: theme === "dark", fontFamily: FONT, fontSize: "13px" }, securityLevel: "strict", suppressErrorRendering: true, fontFamily: FONT, htmlLabels: false, flowchart: { htmlLabels: false, curve: "basis", padding: 12 } });
    look = theme;
  }
  try {
    return sanitizeMermaidSvg((await mermaid.render(id, code)).svg);
  } finally {
    // Yarıda kalan çizim sayfanın sonuna artık bırakır.
    for (const left of [id, `d${id}`]) document.getElementById(left)?.remove();
  }
}

const sizeOf = (svg) => {
  const n = /viewBox="([^"]+)"/.exec(svg)?.[1].split(/[\s,]+/).map(Number) || [];
  return n.length === 4 && n[2] > 0 && n[3] > 0 ? { width: Math.ceil(n[2]), height: Math.ceil(n[3]) } : { width: 640, height: 360 };
};
// Renkler kök öğenin `style` değişkenlerindedir; yalnız genişlik sınırı kalkar.
const asImage = (svg, { width, height }) => svg.replace(/<svg([^>]*)>/, (_, a) => `<svg${a.replace(/\s(?:width|height)="[^"]*"/g, "").replace(/max-width:[^;"]*;?/, "")} width="${width}" height="${height}">`);

/** "Parse error on line 3: …" iletisinden satır ve kısa neden. */
const explain = (e) => {
  const text = String(e?.message || e || "");
  const line = /line (\d+)/i.exec(text)?.[1];
  return line ? `Diyagramın ${line}. satırında yazım hatası var.` : `Diyagram çizilemedi: ${text.split("\n")[0].slice(0, 160)}`;
};

export default function MermaidBlock({ code, theme: wanted, onPreview }) {
  const own = useId().replace(/[^a-zA-Z0-9]/g, "");
  const [s, setS] = useState({ svg: "", error: "" });
  const [asCode, setAsCode] = useState(false);
  const [zoom, setZoom] = useState(false);
  const [docTheme, setDocTheme] = useState(() => (document.documentElement.dataset.theme === "light" ? "light" : "dark"));
  const view = useRef(null);
  const theme = wanted || docTheme;
  const text = String(code || "").replace(/\r\n/g, "\n").trim();

  useEffect(() => {
    if (wanted) return undefined;
    const seen = new MutationObserver(() => setDocTheme(document.documentElement.dataset.theme === "light" ? "light" : "dark"));
    seen.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => seen.disconnect();
  }, [wanted]);
  useEffect(() => {
    let alive = true;
    seq += 1;
    const id = `mmd${own}${seq}`;
    queue = queue.then(() => (alive ? draw(text, theme, id) : "")).then(
      (svg) => alive && setS({ svg, error: svg ? "" : "Diyagram boş." }),
      (e) => alive && setS({ svg: "", error: explain(e) })
    );
    return () => {
      alive = false;
    };
  }, [text, theme, own]);

  const size = sizeOf(s.svg);
  const picture = s.svg ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(asImage(s.svg, size))}` : "";
  const png = () => svgToPng(asImage(s.svg, size), { ...size, background: LOOK[theme].background });
  const showCode = asCode || s.error;
  return (
    <div className="media-block">
      <MediaCard
        icon={Workflow}
        name="Diyagram"
        testId="mermaid-diagram-card"
        actions={
          <>
            {s.svg && <PanelButton icon={asCode ? Eye : Code2} label={asCode ? "Diyagramı göster" : "Kodu göster"} iconClassName="!w-3.5 !h-3.5" onClick={() => setAsCode((v) => !v)} />}
            {s.svg && !asCode && <ActButton icon={ImageDown} label="Resim olarak indir" done="İndirildi" fail="İndirilemedi" run={async () => saveAs(await png(), "diyagram.png")} />}
            {onPreview && <PanelButton icon={PanelRight} label="Yan panelde aç" iconClassName="!w-3.5 !h-3.5" onClick={() => onPreview({ lang: "mermaid", code })} />}
            <CopyButton text={text} label="Kodu kopyala" />
          </>
        }
      >
        {s.error && <p className="media-problem" role="alert">{s.error}</p>}
        {showCode ? (
          <div className="media-code-body"><CodeView rows={text.split("\n").map((t, i) => ({ num: i + 1, text: t }))} lang="markdown" theme={theme} /></div>
        ) : s.svg ? (
          <button ref={view} type="button" className="media-diagram" aria-label="Diyagramı büyüt" title="Büyüt" data-shot={picture} data-shot-name="Diyagram" onClick={() => setZoom(true)} style={{ "--w": `${size.width}px` }} dangerouslySetInnerHTML={{ __html: s.svg }} />
        ) : (
          <MediaState busy title="Diyagram çiziliyor" style={{ height: 200 }} />
        )}
      </MediaCard>
      {zoom && <Lightbox from={view.current} onClose={() => setZoom(false)} />}
    </div>
  );
}
