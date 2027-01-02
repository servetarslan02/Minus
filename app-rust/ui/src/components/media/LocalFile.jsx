import React, { Suspense, lazy, useState } from "react";
import { AppWindow, AudioLines, Box, Braces, Clapperboard, Code2, FileQuestion, FileSpreadsheet, FileText, Image, Presentation, Table2 } from "lucide-react";
import CodeView from "../chat/messages/CodeView.jsx";
import { PanelButton } from "../drawers/SidePanel.jsx";
import ImageView from "./ImageView.jsx";
import WebFrame from "./WebFrame.jsx";
import MediaCard, { CopyButton, FileMenu, Fold, FoldRow, MediaError, MediaState } from "./MediaCard.jsx";
import { AudioView, VideoView } from "./Player.jsx";
import { openInPanel, revealFile, useFile, useFlash, useText } from "./files.js";
import { detectPrismLang } from "../../utils/chat/codeTheme.js";
import { basenameOf, detectMediaKind, formatBytes } from "../../utils/files/media.js";

const Model3DViewer = lazy(() => import("./Model3DViewer.jsx"));
const DataTableCard = lazy(() => import("../markdown/DataTableCard.jsx"));
const PdfView = lazy(() => import("./PdfView.jsx"));
const OfficeView = lazy(() => import("./OfficeView.jsx"));

const MAX_TEXT_BYTES = 1024 * 1024;

function TextFile({ path, alt, full, theme, ext, extra }) {
  const file = useFile(path, "text");
  const s = useText(file, MAX_TEXT_BYTES);
  const name = alt || basenameOf(path);
  const plain = ["txt", "log", "md"].includes(ext);
  return (
    <MediaCard icon={FileText} name={name} full={full} className="media-code" testId="text-card" actions={<>{extra}{s.text && <CopyButton text={s.text} />}<FileMenu path={path} kind="text" file={file} name={basenameOf(path)} full={full} /></>}>
      {s.error ? (
        <MediaError file={file} error={s.error} retry={file.retry} style={{ height: 160 }} />
      ) : s.text === null ? (
        <MediaState busy title="Dosya okunuyor" style={{ height: 160 }} />
      ) : (
        <div className="media-code-body" style={full ? { flex: 1, overflow: "auto" } : { maxHeight: 460, overflow: "auto" }}>
          <CodeView rows={s.text.split("\n").map((text, i) => ({ num: i + 1, text }))} lang={plain ? "plain" : detectPrismLang(ext)} theme={theme} wrap={plain} limit={2000} />
        </div>
      )}
      {s.cut && <p className="media-note">Dosyanın ilk 1 MB'ı gösteriliyor.</p>}
    </MediaCard>
  );
}

/** Tam boy açılan web sayfası çalışır hâliyle görünür; kaynağına düğmeyle geçilir. */
function WebPage({ path, alt, theme }) {
  const file = useFile(path, "text");
  const s = useText(file, MAX_TEXT_BYTES);
  const [source, setSource] = useState(false);
  if (source || s.cut) return <TextFile path={path} alt={alt} theme={theme} ext="html" full extra={!s.cut && <PanelButton icon={AppWindow} label="Sayfayı göster" onClick={() => setSource(false)} />} />;
  return (
    <MediaCard icon={AppWindow} name={alt || basenameOf(path)} full className="media-code" testId="web-page-card" actions={<><PanelButton icon={Code2} label="Kodu göster" onClick={() => setSource(true)} /><FileMenu path={path} kind="text" file={file} name={basenameOf(path)} full /></>}>
      {s.error ? <MediaError file={file} error={s.error} retry={file.retry} style={{ height: 160 }} /> : s.text === null ? <MediaState busy title="Sayfa açılıyor" style={{ height: 160 }} /> : <div style={{ flex: 1, minHeight: 0 }}><WebFrame html={s.text} theme={theme} fill /></div>}
    </MediaCard>
  );
}

function UnknownFile({ path, alt, ext }) {
  return (
    <MediaCard
      icon={FileQuestion}
      name={alt || basenameOf(path)}
      testId="file-card"
      meta={<span>{ext ? `.${ext} dosyası burada açılmaz` : "türü belli değil"}</span>}
      actions={<FileMenu path={path} kind="unknown" name={basenameOf(path)} full />}
    />
  );
}

const WAIT = { "3d": ["Model açılıyor", 360], pdf: ["PDF açılıyor", 560], table: ["Tablo okunuyor", 240], json: ["Dosya okunuyor", 160], office: ["Dosya açılıyor", 200] };

const ROWS = { image: ["Resim", Image], audio: ["Ses", AudioLines], video: ["Video", Clapperboard], "3d": ["3B model", Box], pdf: ["PDF", FileText], table: ["Tablo", Table2], json: ["JSON", Braces], text: ["Dosya", FileText], docx: ["Word", FileText], pptx: ["PowerPoint", Presentation], office: ["Excel", FileSpreadsheet] };

/** Kapalı dosya: içeriği inmez, yalnız adı ve boyutu sorulur. */
function FileRow({ path, alt, kind, ext }) {
  const { info, error } = useFile(path, kind);
  const [verb, icon] = ROWS[ext] || ROWS[kind];
  return <FoldRow icon={icon} verb={verb} name={alt || basenameOf(path)} meta={error ? "açılamıyor" : info?.width ? `${info.width} × ${info.height}` : info ? formatBytes(info.size) : ""} />;
}

function FileView({ path, alt, theme, full, kind, ext }) {
  const props = { path, alt, full };
  if (kind === "image") return <ImageView {...props} />;
  if (kind === "audio") return <AudioView {...props} />;
  if (kind === "video") return <VideoView {...props} />;
  if (kind === "text" && full && ext === "html") return <div className="media-block" data-full><WebPage {...props} theme={theme} /></div>;
  if (kind === "text") return <div className="media-block" data-full={full || undefined}><TextFile {...props} theme={theme} ext={ext} /></div>;
  const View = { "3d": Model3DViewer, pdf: PdfView, table: DataTableCard, json: DataTableCard, office: OfficeView }[kind];
  if (!View) return <div className="media-block"><UnknownFile path={path} alt={alt} ext={ext} /></div>;
  const [title, height] = WAIT[kind];
  return (
    <Suspense fallback={<div className="media-block" data-full={full || undefined}><MediaCard name={alt || basenameOf(path)}><MediaState busy title={title} style={{ height: full ? undefined : height }} /></MediaCard></div>}>
      <View {...props} kind={kind} />
    </Suspense>
  );
}

/** Yerel bir dosyayı türüne uygun görüntüleyiciyle gösterir; sohbette tek satıra kapanabilir. */
const LocalFile = React.memo(function LocalFile({ path, alt = "", theme, full = false }) {
  const { kind, ext } = detectMediaKind(path);
  const view = <FileView path={path} alt={alt} theme={theme} full={full} kind={kind} ext={ext} />;
  if (full || kind === "unknown") return view;
  return <Fold what={path} row={<FileRow path={path} alt={alt} kind={kind} ext={ext} />}>{view}</Fold>;
});

export default LocalFile;

/** Metnin içinde geçen yerel dosya: tıklayınca yan panelde açılır, açılamayan tür klasöründe gösterilir. */
export function FileLink({ path, children }) {
  const [note, flash] = useFlash(3000);
  const { kind } = detectMediaKind(path);
  const open = () => (kind === "unknown" ? revealFile(path) : openInPanel(path)).catch((e) => flash(e.message));
  return (
    <button type="button" className="file-link" title={note || path} onClick={open}>
      {children}
      {note && <span className="file-link-note" role="alert">{note}</span>}
    </button>
  );
}
