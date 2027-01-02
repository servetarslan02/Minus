import React, { useEffect, useRef, useState } from "react";
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import PathInput from "../common/PathInput.jsx";
import { PillGroup } from "../common/SettingControls.jsx";
import { Field, Row, Section } from "../common/StudioPrimitives.jsx";

/** Sunucunun yanıtından okunur tek cümle. */
function ingestText(r) {
  if (r.ok === false) return r.error || "Eklenemedi.";
  const parts = [
    r.files_scanned !== undefined && `${r.files_scanned} dosyaya bakıldı`,
    r.sessions_indexed !== undefined && `${r.sessions_indexed} sohbet eklendi`,
    r.chunks_added !== undefined && `${r.chunks_added} yeni parça`,
    r.pruned_missing > 0 && `silinmiş ${r.pruned_missing} dosya çıkarıldı`,
    r.scan_budget_reached && "süre doldu, kalanı için yeniden ekle",
  ].filter(Boolean);
  return parts.length ? `${parts.join(", ")}.` : "Eklendi.";
}

/** Aranacak belgeleri ekleme: klasör, tek dosya, yapıştırılan metin ve eski sohbetler. */
export default function DocumentAdd({ toast, loadStats }) {
  const [folderPath, setFolderPath] = useState("");
  const [filePath, setFilePath] = useState("");
  const [inlinePath, setInlinePath] = useState("hizli-not.md");
  const [inlineText, setInlineText] = useState("");
  const [kind, setKind] = useState("folder");
  const [busy, setBusy] = useState({});
  const [lastLog, setLastLog] = useState("");
  const ingestAbortRef = useRef(null);
  const archiveAbortRef = useRef(null);
  useEffect(() => () => {
    ingestAbortRef.current?.abort();
    archiveAbortRef.current?.abort();
  }, []);

  const syncFolder = async () => {
    if (!folderPath.trim()) return toast?.("Klasörü seç.", "err");
    ingestAbortRef.current?.abort();
    const ctrl = new AbortController();
    ingestAbortRef.current = ctrl;
    setBusy((b) => ({ ...b, ingest: true }));
    try {
      const r = await api("/api/rag/sync-folder", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({ path: folderPath.trim() }),
        signal: ctrl.signal,
      });
      if (ctrl.signal.aborted) return;
      setLastLog(ingestText(r));
      toast?.(r.ok === false ? r.error : "Klasör eklendi.", r.ok === false ? "err" : "ok");
      loadStats();
    } catch (e) {
      if (e?.name !== "AbortError" && !ctrl.signal.aborted) toast?.(e.message, "err");
    } finally {
      if (ingestAbortRef.current === ctrl) setBusy((b) => ({ ...b, ingest: false }));
    }
  };

  const ingestFile = async () => {
    if (!filePath.trim()) return toast?.("Dosyayı seç.", "err");
    ingestAbortRef.current?.abort();
    const ctrl = new AbortController();
    ingestAbortRef.current = ctrl;
    setBusy((b) => ({ ...b, ingest: true }));
    try {
      const r = await api("/api/rag/ingest-file", {
        method: "POST",
        body: JSON.stringify({ path: filePath.trim() }),
        signal: ctrl.signal,
      });
      if (ctrl.signal.aborted) return;
      setLastLog(ingestText(r));
      toast?.(
        r.ok ? `${r.chunks_added || 0} parça eklendi.` : r.error || "Hata",
        r.ok ? "ok" : "err"
      );
      loadStats();
    } catch (e) {
      if (e?.name !== "AbortError" && !ctrl.signal.aborted) toast?.(e.message, "err");
    } finally {
      if (ingestAbortRef.current === ctrl) setBusy((b) => ({ ...b, ingest: false }));
    }
  };

  const ingestInline = async () => {
    if (!inlineText.trim()) return toast?.("Metin boş olamaz.", "err");
    setBusy((b) => ({ ...b, ingest: true }));
    try {
      const r = await api("/api/rag/ingest", {
        method: "POST",
        body: JSON.stringify({ path: inlinePath.trim() || "inline.md", text: inlineText }),
      });
      setLastLog(ingestText(r));
      if (r.ok) setInlineText("");
      toast?.(
        r.ok ? `${r.chunks_added || 0} parça eklendi.` : r.error || "Hata",
        r.ok ? "ok" : "err"
      );
      loadStats();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, ingest: false }));
    }
  };

  const archiveSessions = async () => {
    archiveAbortRef.current?.abort();
    const ctrl = new AbortController();
    archiveAbortRef.current = ctrl;
    setBusy((b) => ({ ...b, archive: true }));
    try {
      const r = await api("/api/rag/archive-sessions", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({ limit: 50 }),
        signal: ctrl.signal,
      });
      if (ctrl.signal.aborted) return;
      setLastLog(ingestText(r));
      if (r.ok === false) {
        toast?.(r.error || "Sohbetler eklenemedi", "err");
      } else {
        toast?.(`${r.sessions_indexed ?? 0} sohbet eklendi.`, "ok");
      }
      loadStats();
    } catch (e) {
      if (e?.name !== "AbortError" && !ctrl.signal.aborted) toast?.(e.message, "err");
    } finally {
      if (archiveAbortRef.current === ctrl) setBusy((b) => ({ ...b, archive: false }));
    }
  };

  const ways = {
    folder: { run: syncFolder, ready: folderPath.trim(), label: "Klasörü ekle", hint: "İçindeki PDF, Word, Excel, Markdown, kod ve metin dosyaları okunur. Yeniden eklersen yalnız değişenler işlenir." },
    file: { run: ingestFile, ready: filePath.trim(), label: "Dosyayı ekle", hint: "PDF, Word, Excel, PowerPoint, resim ya da metin. Resimlerdeki yazı da okunur." },
    text: { run: ingestInline, ready: inlineText.trim(), label: "Metni ekle" },
  };
  const way = ways[kind];
  return (
    <>
      <Section>
        <div className="flex flex-col gap-4 items-start">
          <PillGroup label="Ne eklenecek" value={kind} onChange={setKind} options={[{ value: "folder", label: "Klasör" }, { value: "file", label: "Tek dosya" }, { value: "text", label: "Metin" }]} />
          {kind === "folder" && <Field label="Klasör" hint={way.hint} className="w-full"><PathInput mode="folder" value={folderPath} onChange={setFolderPath} title="Klasör" placeholder="C:\Belgeler\Notlar" toast={toast} /></Field>}
          {kind === "file" && <Field label="Dosya" hint={way.hint} className="w-full"><PathInput value={filePath} onChange={setFilePath} title="Dosya" placeholder="C:\Belgeler\rapor.pdf" toast={toast} /></Field>}
          {kind === "text" && (
            <>
              <Field label="Belgenin adı" className="w-full max-w-[360px]"><input className="ui-input" value={inlinePath} onChange={(e) => setInlinePath(e.target.value)} placeholder="not-adi.md" /></Field>
              <Field label="Metin" className="w-full"><textarea className="ui-input min-h-[150px] resize-y" value={inlineText} onChange={(e) => setInlineText(e.target.value)} placeholder="Metni buraya yapıştır…" /></Field>
            </>
          )}
          <Button size="md" variant="primary" disabled={busy.ingest || !way.ready} onClick={way.run}>{busy.ingest ? "Ekleniyor…" : way.label}</Button>
        </div>
      </Section>
      <div className="st-list">
        <Row data-setting="index-chats" title="Eski sohbetler" desc="Son 50 sohbeti de aranabilir yapar." right={<Button size="md" variant="secondary" disabled={busy.archive} onClick={archiveSessions}>{busy.archive ? "Ekleniyor…" : "Sohbetleri ekle"}</Button>} />
      </div>
      {lastLog && <p role="status" className="st-note">{lastLog}</p>}
    </>
  );
}
