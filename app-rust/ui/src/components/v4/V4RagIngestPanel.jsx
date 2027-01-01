import React from "react";
import { FolderOpen } from "lucide-react";
import { Button } from "../ui.jsx";
import { Choices, Field, Module, Notice, Row } from "../settings/kit.jsx";
import { pickPath } from "../settings/AddModel.jsx";

export default function V4RagIngestPanel({ ingestMode, setIngestMode, folderPath, setFolderPath, syncFolder, filePath, setFilePath, ingestFile, inlinePath, setInlinePath, inlineText, setInlineText, ingestInline, archiveSessions, lastLog, busy, toast }) {
  const isFolder = ingestMode === "folder";
  const path = isFolder ? folderPath : filePath;
  const setPath = isFolder ? setFolderPath : setFilePath;
  const add = ingestMode === "text" ? ingestInline : isFolder ? syncFolder : ingestFile;
  const empty = ingestMode === "text" ? !inlineText.trim() : !path.trim();
  return (
    <Module id="docs-add" sub="Klasör, dosya, metin ya da eski sohbetler" actions={<Choices label="Ne eklenecek" value={ingestMode} onChange={setIngestMode} options={[{ value: "folder", label: "Klasör" }, { value: "file", label: "Dosya" }, { value: "text", label: "Metin" }]} />}>
      <div className="set-form" data-setting="rag-add">
        {ingestMode === "text" ? (
          <>
            <Field label="Adı" span={4}>
              <input value={inlinePath} onChange={(e) => setInlinePath(e.target.value)} className="ui-input" />
            </Field>
            <Field label="Metin">
              <textarea rows={5} value={inlineText} onChange={(e) => setInlineText(e.target.value)} className="ui-input" />
            </Field>
          </>
        ) : (
          <div className="set-field">
            <span>{isFolder ? "Klasör" : "Dosya"}</span>
            <div className="flex gap-1.5">
              <input aria-label={isFolder ? "Klasör" : "Dosya"} value={path} onChange={(e) => setPath(e.target.value)} placeholder={isFolder ? "D:\\Belgeler\\Notlar" : "D:\\Belgeler\\rapor.pdf"} className="ui-input min-w-0 flex-1 font-mono !text-[12.5px]" />
              <Button className="!h-[34px]" onClick={async () => { const p = await pickPath(isFolder ? "folder" : "file", isFolder ? "Klasör seç" : "Dosya seç", path, toast); if (p) setPath(p); }}>
                <FolderOpen className="w-3.5 h-3.5" /> Seç
              </Button>
            </div>
            <small>{isFolder ? "İçindeki PDF, Word, Excel, PowerPoint, Markdown, kod ve metin dosyaları eklenir; değişenler güncellenir." : "PDF, Word, Excel, PowerPoint, TXT ya da yazı içeren resim."}</small>
          </div>
        )}
        <div className="flex justify-end">
          <Button variant="primary" disabled={busy.ingest || empty} onClick={add}>{busy.ingest ? "Ekleniyor" : "Ekle"}</Button>
        </div>
      </div>
      {lastLog && <Notice tone={lastLog.ok === false ? "danger" : "info"}>{lastLog.text}</Notice>}
      <Row id="rag-archive" title="Geçmiş sohbetler" desc="Son 50 sohbeti belgelerle birlikte aranabilir yapar.">
        <Button disabled={busy.archive} onClick={archiveSessions}>{busy.archive ? "Ekleniyor" : "Sohbetleri ekle"}</Button>
      </Row>
    </Module>
  );
}
