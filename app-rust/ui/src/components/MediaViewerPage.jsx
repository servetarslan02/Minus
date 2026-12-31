import React, { Suspense, lazy } from "react";
import { FileAudio, FileText, FileVideo, Image as ImageIcon } from "lucide-react";
import DataTableCard from "./DataTableCard.jsx";

const Model3DViewer = lazy(() => import("./Model3DViewer.jsx"));

export function detectMediaKind(rawPath) {
  const clean = String(rawPath || "").split(/[?#]/)[0].trim();
  const m = clean.match(/\.([a-zA-Z0-9]+)$/);
  const ext = m ? m[1].toLowerCase() : "";
  if (["glb", "gltf", "fbx", "obj", "stl"].includes(ext)) return { kind: "3d", ext };
  if (["wav", "mp3", "ogg", "m4a", "flac"].includes(ext)) return { kind: "audio", ext };
  if (["mp4", "webm"].includes(ext)) return { kind: "video", ext };
  if (ext === "pdf") return { kind: "pdf", ext };
  if (["csv", "json"].includes(ext)) return { kind: "table", ext };
  if (["png", "jpg", "jpeg", "webp", "gif", "svg", "bmp", "ico"].includes(ext)) return { kind: "image", ext };
  return { kind: "unknown", ext };
}

/** Yerel dosyayı türüne uygun uçtan verir: tablolar metin okuma ucundan, ikili medya akış ucundan. */
export function localMediaUrl(rawPath, kind) {
  const ep = kind === "table" ? "/api/file" : kind === "image" ? "/api/local-image" : "/api/local-media";
  return `${ep}?path=${encodeURIComponent(rawPath)}`;
}

export function basenameOf(rawPath) {
  const clean = String(rawPath || "").split(/[?#]/)[0];
  const parts = clean.split(/[\\/]/);
  return parts[parts.length - 1] || clean;
}

export default function MediaViewerPage({ rawPath }) {
  const decoded = (() => {
    try {
      return decodeURIComponent(String(rawPath || "").trim());
    } catch {
      return String(rawPath || "").trim();
    }
  })();
  const { kind, ext } = detectMediaKind(decoded);
  const fileName = basenameOf(decoded);
  const mediaUrl = localMediaUrl(decoded, kind);

  return (
    <div className="w-screen h-screen bg-[var(--bg-canvas)] text-[var(--text-primary)] flex flex-col overflow-hidden">
      {kind === "3d" ? (
        <Suspense
          fallback={
            <div className="flex-1 flex items-center justify-center text-xs font-mono text-[var(--accent-text)]">
              3B görüntüleyici hazırlanıyor…
            </div>
          }
        >
          <Model3DViewer mediaUrl={mediaUrl} rawPath={decoded} fileName={fileName} ext={ext} fullHeight />
        </Suspense>
      ) : kind === "table" ? (
        <div className="flex-1 p-4 overflow-auto">
          <DataTableCard mediaUrl={mediaUrl} rawPath={decoded} fileName={fileName} ext={ext} />
        </div>
      ) : kind === "pdf" ? (
        <div className="flex-1 flex flex-col">
          <div className="h-[48px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] flex items-center gap-2 text-xs font-mono shrink-0">
            <FileText className="w-4 h-4 text-[var(--danger-text)] shrink-0" />
            <span className="truncate">{fileName}</span>
          </div>
          <iframe
            src={mediaUrl}
            title={fileName}
            sandbox="allow-same-origin"
            referrerPolicy="no-referrer"
            className="flex-1 w-full border-0 bg-white"
          />
        </div>
      ) : kind === "video" ? (
        <div className="flex-1 flex flex-col items-center justify-center p-4 gap-3">
          <div className="flex items-center gap-2 text-xs font-mono text-[var(--text-secondary)]">
            <FileVideo className="w-4 h-4 text-[var(--accent-text)]" />
            <span>{fileName}</span>
          </div>
          <video
            src={mediaUrl}
            controls
            playsInline
            className="max-w-full max-h-[85vh] rounded-xl border border-[var(--border)] bg-black shadow-2xl"
          />
        </div>
      ) : kind === "audio" ? (
        <div className="flex-1 flex flex-col items-center justify-center p-6 gap-4">
          <div className="flex items-center gap-2 text-sm font-mono text-[var(--success-text)]">
            <FileAudio className="w-5 h-5" />
            <span>{fileName}</span>
          </div>
          <audio src={mediaUrl} controls className="w-full max-w-md" />
        </div>
      ) : kind === "image" ? (
        <div className="flex-1 flex flex-col items-center justify-center p-4 gap-2">
          <div className="flex items-center gap-2 text-xs font-mono text-[var(--text-secondary)]">
            <ImageIcon className="w-4 h-4 text-[var(--accent-text)]" />
            <span>{fileName}</span>
          </div>
          <img
            src={mediaUrl}
            alt={fileName}
            className="max-w-full max-h-[88vh] rounded-xl object-contain shadow-2xl"
          />
        </div>
      ) : (
        <div className="flex-1 flex items-center justify-center text-sm font-mono text-[var(--danger-text)] p-6">
          Desteklenmeyen medya türü: {fileName || "(boş)"}
        </div>
      )}
    </div>
  );
}
