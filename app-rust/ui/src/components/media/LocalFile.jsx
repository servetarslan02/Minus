import React, { Suspense, lazy } from "react";
import { FileQuestion, FileText } from "lucide-react";
import CodeView from "../chat/CodeView.jsx";
import ImageView from "./ImageView.jsx";
import MediaCard, { CopyButton, FileMenu, MediaError, MediaState } from "./MediaCard.jsx";
import { AudioView, VideoView } from "./Player.jsx";
import { openInPanel, revealFile, useFile, useFlash, useText } from "./files.js";
import { detectPrismLang } from "../../utils/codeTheme.js";
import { basenameOf, detectMediaKind } from "../../utils/media.js";

const Model3DViewer = lazy(() => import("../Model3DViewer.jsx"));
const DataTableCard = lazy(() => import("../DataTableCard.jsx"));
const PdfView = lazy(() => import("./PdfView.jsx"));
const OfficeView = lazy(() => import("./OfficeView.jsx"));

const MAX_TEXT_BYTES = 1024 * 1024;

function TextFile({ path, alt, full, theme, ext }) {
  const file = useFile(path, "text");
  const s = useText(file, MAX_TEXT_BYTES);
  const name = alt || basenameOf(path);
  const plain = ["txt", "log", "md"].includes(ext);
  return (
    <MediaCard icon={FileText} name={name} full={full} className="media-code" testId="text-card" actions={<>{s.text && <CopyButton text={s.text} />}<FileMenu path={path} kind="text" file={file} name={basenameOf(path)} full={full} /></>}>
      {s.error ? (
        <MediaError error={s.error} retry={file.retry} style={{ height: 160 }} />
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

/** Yerel bir dosyayı türüne uygun görüntüleyiciyle gösterir. */
const LocalFile = React.memo(function LocalFile({ path, alt = "", theme, full = false }) {
  const { kind, ext } = detectMediaKind(path);
  const props = { path, alt, full };
  if (kind === "image") return <ImageView {...props} />;
  if (kind === "audio") return <AudioView {...props} />;
  if (kind === "video") return <VideoView {...props} />;
  if (kind === "text") return <div className="media-block" data-full={full || undefined}><TextFile {...props} theme={theme} ext={ext} /></div>;
  const View = { "3d": Model3DViewer, pdf: PdfView, table: DataTableCard, json: DataTableCard, office: OfficeView }[kind];
  if (!View) return <div className="media-block"><UnknownFile path={path} alt={alt} ext={ext} /></div>;
  const [title, height] = WAIT[kind];
  return (
    <Suspense fallback={<div className="media-block" data-full={full || undefined}><MediaCard name={alt || basenameOf(path)}><MediaState busy title={title} style={{ height: full ? undefined : height }} /></MediaCard></div>}>
      <View {...props} kind={kind} />
    </Suspense>
  );
});

export default LocalFile;

/** Metnin içinde geçen yerel dosya: tıklayınca yan panelde açılır, açılamayan tür klasöründe gösterilir. */
export function FileLink({ path, children }) {
  const [note, flash] = useFlash(3000);
  const { kind } = detectMediaKind(path);
  const open = () => (kind === "unknown" ? revealFile(path).catch((e) => flash(e.message)) : openInPanel(path));
  return (
    <button type="button" className="file-link" title={note || path} onClick={open}>
      {children}
      {note && <span className="file-link-note" role="alert">{note}</span>}
    </button>
  );
}
