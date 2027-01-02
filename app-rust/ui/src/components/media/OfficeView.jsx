import React, { useEffect, useRef, useState } from "react";
import { FileSpreadsheet, FileText, Presentation } from "lucide-react";
import { Tabs } from "radix-ui";
import { DataGrid } from "../markdown/DataTableCard.jsx";
import { fetchLocal, useFile, useNear } from "./files.js";
import MediaCard, { BigButton, FileMenu, MediaError, MediaState, OutsideButton, useBig } from "./MediaCard.jsx";
import { basenameOf, detectMediaKind, formatBytes } from "../../utils/files/media.js";
import { readSlides, readWorkbook } from "../../utils/files/office.js";
import { checkZip } from "../../utils/files/unzip.js";
import { plainBulletCss, plainSymbolsIn } from "../../utils/chat/wordSymbols.js";

const MAX_BYTES = 40 * 1024 * 1024;
const MAX_PARAGRAPHS = 60_000;
const ICONS = { docx: FileText, xlsx: FileSpreadsheet, xlsm: FileSpreadsheet, pptx: Presentation };

/** Word'ü çizen kitaplık dosyayı kendi açar; şişen ya da arayüzü donduracak kadar uzun belge ona hiç verilmez. */
async function checkWord(data) {
  let paragraphs = 0;
  await checkZip(data, {
    seen: (name, chunk) => {
      if (/^word\/[^/]+\.xml$/.test(name)) paragraphs += chunk.match(/<w:p[ >/]/g)?.length || 0;
      if (paragraphs > MAX_PARAGRAPHS) throw new Error("Belge burada gösterilemeyecek kadar uzun; kendi programında aç.");
    },
  });
  return { word: data };
}

/** Word belgesini sayfa düzeniyle çizer. Bağlantılar çalışmaz, gömülü web içeriği alınmaz. */
function Word({ data, full, file }) {
  const box = useRef(null);
  const [state, setState] = useState("busy");
  useEffect(() => {
    let alive = true;
    let fit = null;
    const host = box.current;
    const root = host.shadowRoot || host.attachShadow({ mode: "open" });
    (async () => {
      const { renderAsync } = await import("docx-preview");
      const page = document.createElement("div");
      const styles = document.createElement("div");
      await renderAsync(data, page, styles, { inWrapper: true, ignoreLastRenderedPageBreak: false, renderAltChunks: false, useBase64URL: true, experimental: false, debug: false });
      if (!alive) return;
      for (const a of page.querySelectorAll("a")) a.removeAttribute("href");
      for (const el of page.querySelectorAll("iframe, object, embed, script, link")) el.remove();
      for (const el of page.querySelectorAll("img, image")) {
        const src = el.getAttribute("src") || el.getAttribute("href") || "";
        if (src && !/^(data|blob):/i.test(src)) el.remove();
      }
      for (const el of styles.querySelectorAll("style")) el.textContent = plainBulletCss(el.textContent);
      plainSymbolsIn(page);
      const own = document.createElement("style");
      own.textContent = ".docx-wrapper{background:transparent!important;padding:12px!important;gap:12px}.docx-wrapper>section.docx{box-shadow:0 1px 3px rgba(0,0,0,.25)!important;margin-bottom:12px!important}";
      root.replaceChildren(styles, own, page);
      // Sayfa karttan genişse küçülür; satırlar kayıp belgenin düzeni bozulmaz.
      const widest = Math.max(1, ...[...page.querySelectorAll("section.docx")].map((el) => parseFloat(el.style.width) * (el.style.width.endsWith("pt") ? 96 / 72 : 1) || 0));
      fit = new ResizeObserver(([e]) => {
        page.style.zoom = String(Math.min(1, Math.max(0.3, (e.contentRect.width - 24) / widest)));
      });
      fit.observe(host);
      setState("ok");
    })().catch(() => alive && setState("bad"));
    return () => {
      alive = false;
      fit?.disconnect();
    };
  }, [data]);
  if (state === "bad") return <MediaError file={file} error="Word belgesi okunamadı: dosya bozuk olabilir." style={{ height: 180 }} />;
  return (
    <>
      {state === "busy" && <MediaState busy title="Belge açılıyor" style={{ height: 200 }} />}
      <div ref={box} className="doc-scroll" hidden={state === "busy"} style={full ? undefined : { maxHeight: 560 }} tabIndex={0} role="document" />
    </>
  );
}

function Sheets({ book, full }) {
  const [at, setAt] = useState(book.sheets[0].name);
  const sheet = book.sheets.find((s) => s.name === at) || book.sheets[0];
  const many = book.sheets.length > 1;
  return (
    <>
      <DataGrid key={sheet.name} table={sheet.table} full={full} toolbar={sheet.table.rows.length > 8} note={sheet.more} />
      {many && (
        <Tabs.Root value={sheet.name} onValueChange={setAt}>
          <Tabs.List aria-label="Sayfalar" className="panel-tabs sheet-tabs">
            {book.sheets.map((s) => <Tabs.Trigger key={s.name} value={s.name}>{s.name}</Tabs.Trigger>)}
          </Tabs.List>
        </Tabs.Root>
      )}
    </>
  );
}

function Slides({ slides, full }) {
  return (
    <ol className="slide-list" style={full ? undefined : { maxHeight: 420 }} tabIndex={0}>
      {slides.map((s, i) => (
        <li key={i}>
          <span className="slide-no">{i + 1}</span>
          <div>
            <h4>{s.title || "Başlıksız slayt"}</h4>
            {s.lines.map((l, k) => <p key={k}>{l}</p>)}
          </div>
        </li>
      ))}
    </ol>
  );
}

export default function OfficeView({ path, alt = "", full = false }) {
  const file = useFile(path, "office");
  const { ref, near } = useNear("500px");
  const { ext } = detectMediaKind(path);
  const [s, setS] = useState({ error: "" });
  const { src, info } = file;
  useEffect(() => {
    if (!near || !src) return undefined;
    if (info.size > MAX_BYTES) {
      setS({ error: "Dosya 40 MB'tan büyük; kendi programında aç." });
      return undefined;
    }
    const stop = new AbortController();
    (async () => {
      const data = await (await fetchLocal(src, { signal: stop.signal })).arrayBuffer();
      const next = ext === "docx" ? await checkWord(data) : ext === "pptx" ? { slides: await readSlides(data) } : { book: await readWorkbook(data) };
      if (!stop.signal.aborted) setS({ error: "", ...next });
    })().catch((e) => e.name !== "AbortError" && setS({ error: /zip|central|corrupt/i.test(e.message) ? "Dosya bozuk ya da yarım yazılmış." : e.message }));
    return () => stop.abort();
  }, [near, src, info, ext]);
  const view = useBig();
  const tall = full || view.big;
  const name = alt || basenameOf(path);
  const error = file.error || (info?.size === 0 ? "Dosya boş." : s.error);
  const meta = s.slides ? `${s.slides.length} slayt, yalnız metin` : info ? formatBytes(info.size) : "";
  return (
    <div ref={ref} className="media-block" data-full={full || undefined}>
      <MediaCard icon={ICONS[ext]} name={name} meta={meta} full={full} view={view} testId="office-card" actions={<>{info && <OutsideButton path={info.path} />}{!full && !error && <BigButton view={view} />}<FileMenu path={path} kind="office" file={file} name={basenameOf(path)} full={full} outside={false} /></>}>
        {error ? <MediaError file={file} error={error} retry={file.error ? file.retry : undefined} style={{ height: 180 }} />
          : s.word ? <Word data={s.word} full={tall} file={file} />
            : s.book ? <Sheets book={s.book} full={tall} />
              : s.slides ? <Slides slides={s.slides} full={tall} />
                : <MediaState busy title="Dosya açılıyor" style={{ height: 200 }} />}
      </MediaCard>
    </div>
  );
}
