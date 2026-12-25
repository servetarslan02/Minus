import React from "react";
import { Archive, FilePlus2, FileText, FolderSync } from "lucide-react";
import { Button, FieldLabel, Panel } from "../ui.jsx";

export default function V4RagIngestPanel({
  ingestMode, setIngestMode, folderPath, setFolderPath, syncFolder,
  filePath, setFilePath, ingestFile,
  inlinePath, setInlinePath, inlineText, setInlineText, ingestInline,
  archiveSessions, lastLog, busy,
}) {
  return (
        <Panel className="lg:col-span-5 p-4 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-xs font-semibold">İçerik Ekle & Senkronize Et</h3>
            <Button size="xs" variant="secondary" disabled={busy.archive} onClick={archiveSessions}>
              <Archive className="w-3 h-3" />
              {busy.archive ? "Arşivleniyor…" : "Sohbetleri Arşivle"}
            </Button>
          </div>

          <div className="grid grid-cols-3 gap-1 p-1 rounded-lg bg-[var(--bg-sidebar)] border border-[var(--border)]">
            {[
              { id: "folder", label: "Klasör", icon: FolderSync },
              { id: "file", label: "Tek Dosya", icon: FilePlus2 },
              { id: "text", label: "Metin", icon: FileText },
            ].map((m) => {
              const Icon = m.icon;
              const active = ingestMode === m.id;
              return (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => setIngestMode(m.id)}
                  className={`inline-flex items-center justify-center gap-1 py-1.5 rounded-md text-[11px] font-medium transition cursor-pointer ${
                    active
                      ? "bg-[var(--bg-elevated)] text-[var(--text-primary)] shadow-sm"
                      : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <Icon className="w-3 h-3" />
                  {m.label}
                </button>
              );
            })}
          </div>

          {ingestMode === "folder" && (
            <div className="space-y-2.5">
              <FieldLabel>Klasör Yolu (Markdown, Kod, Metin)</FieldLabel>
              <input
                value={folderPath}
                onChange={(e) => setFolderPath(e.target.value)}
                placeholder="C:\Users\serve\Documents\Notlar"
                className="w-full ui-input font-mono text-xs"
              />
              <Button size="sm" variant="primary" className="w-full" disabled={busy.ingest} onClick={syncFolder}>
                <FolderSync className="w-3.5 h-3.5" />
                {busy.ingest ? "Senkronize Ediliyor…" : "Klasörü Senkronize Et"}
              </Button>
            </div>
          )}

          {ingestMode === "file" && (
            <div className="space-y-2.5">
              <FieldLabel>Dosya Yolu (PDF, DOCX, PNG/JPG OCR, TXT)</FieldLabel>
              <input
                value={filePath}
                onChange={(e) => setFilePath(e.target.value)}
                placeholder="C:\Users\serve\Desktop\rapor.pdf"
                className="w-full ui-input font-mono text-xs"
              />
              <Button size="sm" variant="primary" className="w-full" disabled={busy.ingest} onClick={ingestFile}>
                <FilePlus2 className="w-3.5 h-3.5" />
                {busy.ingest ? "İndeksleniyor…" : "Dosyayı İndeksle"}
              </Button>
            </div>
          )}

          {ingestMode === "text" && (
            <div className="space-y-2">
              <FieldLabel>Belge Etiketi</FieldLabel>
              <input
                value={inlinePath}
                onChange={(e) => setInlinePath(e.target.value)}
                placeholder="not-adi.md"
                className="w-full ui-input font-mono text-xs"
              />
              <FieldLabel>İçerik</FieldLabel>
              <textarea
                rows={4}
                value={inlineText}
                onChange={(e) => setInlineText(e.target.value)}
                placeholder="RAG deposuna doğrudan eklenecek metni yapıştır…"
                className="w-full ui-input text-xs resize-y"
              />
              <Button size="sm" variant="primary" className="w-full" disabled={busy.ingest} onClick={ingestInline}>
                <FileText className="w-3.5 h-3.5" />
                {busy.ingest ? "Ekleniyor…" : "Metni İndeksle"}
              </Button>
            </div>
          )}

          {lastLog && (
            <pre className="p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)] font-mono text-[10px] text-[var(--text-muted)] overflow-x-auto whitespace-pre-wrap">
              {lastLog}
            </pre>
          )}
        </Panel>
  );
}
