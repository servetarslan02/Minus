import React, { useEffect, useRef, useState } from "react";
import { FolderArchive } from "lucide-react";
import { api, apiOk } from "../../../api.js";
import { confirmAction } from "../../../utils/app/confirmDialog.js";
import { backupDate, backupSize, backupState, defaultParts, partChanges, restoreQuestion, restoreResult } from "../../../utils/files/backups.js";
import { Button } from "../../common/ui.jsx";
import { Checkbox, EmptyState, Nothing, PageActions, Row, Section, Tag } from "../common/StudioPrimitives.jsx";

const TONE = { success: "on", warn: "warn", neutral: "off" };
const EFFECTS = [
  { key: "lost", text: "silinecek", color: "var(--danger-text)" },
  { key: "changed", text: "yedekteki hâline dönecek", color: "var(--warning-text)" },
  { key: "returned", text: "geri gelecek", color: "var(--success-text)" },
  { key: "replaced", text: "yardımcı veritabanı karşılaştırılmadan bütünüyle değişecek", color: "var(--text-secondary)" },
  { key: "unreadable", text: "dosyanın bugünkü hâli okunamıyor, yedektekiyle değişecek", color: "var(--warning-text)" },
];

function PartRow({ part, checked, disabled, onToggle }) {
  return (
    <Row
      lead={<Checkbox checked={checked} onChange={() => !disabled && onToggle()} label={`${part.label} bölümünü seç`} />}
      title={part.label}
      meta={partChanges(part) ? undefined : "Bugünkü hâliyle aynı"}
    >
      <div className="pl-[30px] pb-1 text-[13px] leading-relaxed">
        {EFFECTS.filter(({ key }) => part[key]?.count > 0).map(({ key, text, color }) => (
          <details key={key}>
            <summary className="cursor-pointer" style={{ color }}>{part[key].count} {text}</summary>
            <ul className="my-1.5 pl-4 flex flex-col gap-0.5 text-[var(--text-secondary)] break-words list-disc">
              {part[key].names.map((name, i) => <li key={i}>{name}</li>)}
              {part[key].count > part[key].names.length && <li>ve {part[key].count - part[key].names.length} tane daha</li>}
            </ul>
          </details>
        ))}
        {part.secrets_to_reenter > 0 && <p className="text-[var(--warning-text)]">{part.secrets_to_reenter} anahtar yedekte saklanmaz, yeniden girmen gerekecek.</p>}
      </div>
    </Row>
  );
}

/** Yedek listesi, geri yüklenirse neyin değişeceği ve onaylı geri yükleme. */
export default function BackupsPage({ tick }) {
  const [backups, setBackups] = useState(null);
  const [selected, setSelected] = useState(null);
  const [parts, setParts] = useState(null);
  const [chosen, setChosen] = useState([]);
  const [busy, setBusy] = useState("");
  const [notice, setNotice] = useState(null);
  const previewRef = useRef(null);
  useEffect(() => () => previewRef.current?.abort(), []);

  const load = async () => {
    try {
      setBackups((await apiOk("/api/maintenance/backups")).backups || []);
    } catch (e) {
      setBackups((old) => old || []);
      setNotice({ bad: true, text: `Yedek listesi okunamadı: ${e.message}` });
    }
  };
  useEffect(() => {
    load();
  }, [tick]);

  const backupAll = async () => {
    setBusy("backup");
    setNotice(null);
    try {
      const r = await apiOk("/api/maintenance/backup-all", { method: "POST", timeoutMs: 0, body: "{}" });
      setNotice({ text: `Yedek alındı: ${r.files_copied} dosya, ${backupSize(r.total_bytes)}. Yeri: ${r.backup_dir}${r.old_backups_removed ? `. ${r.old_backups_removed} eski yedek silindi.` : ""}` });
    } catch (e) {
      setNotice({ bad: true, text: `Yedek alınamadı: ${e.message}` });
    } finally {
      setBusy("");
      load();
    }
  };

  const close = () => {
    previewRef.current?.abort();
    setSelected(null);
    setParts(null);
    setBusy("");
  };

  const open = async (backup) => {
    previewRef.current?.abort();
    const request = new AbortController();
    previewRef.current = request;
    setSelected(backup);
    setParts(null);
    setNotice(null);
    setBusy("preview");
    try {
      const report = await apiOk("/api/maintenance/restore/preview", {
        method: "POST",
        timeoutMs: 0,
        signal: request.signal,
        body: JSON.stringify({ backup: backup.name }),
      });
      if (previewRef.current !== request) return;
      setParts(report.parts);
      setChosen(defaultParts(report.parts));
    } catch (e) {
      if (previewRef.current === request) setNotice({ bad: true, text: e.message });
    } finally {
      if (previewRef.current === request) setBusy("");
    }
  };

  const restore = async () => {
    const ok = await confirmAction({
      title: "Yedeği geri yükle",
      description: restoreQuestion(selected, parts, chosen),
      confirmText: "Geri yükle",
      tone: "danger",
    });
    if (!ok) return;
    setBusy("restore");
    setNotice(null);
    try {
      const report = await api("/api/maintenance/restore", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({ backup: selected.name, parts: chosen }),
      });
      if (report.ok || report.restored) {
        setParts(null);
        setSelected(null);
        setNotice({ bad: !report.ok, done: true, text: [report.error, restoreResult(report)].filter(Boolean).join(" ") });
      } else {
        setNotice({ bad: true, text: report.error || "Geri yüklenemedi." });
      }
    } catch (e) {
      setNotice({ bad: true, text: e.message });
    } finally {
      setBusy("");
      load();
    }
  };

  const toggle = (id) => setChosen((old) => (old.includes(id) ? old.filter((x) => x !== id) : [...old, id]));
  const restoring = busy === "restore";

  return (
    <>
      <PageActions><Button size="md" variant="primary" disabled={Boolean(busy)} onClick={backupAll}>{busy === "backup" ? "Yedekleniyor…" : "Şimdi yedekle"}</Button></PageActions>
      {notice && (
        <div role="status" className={`st-note flex flex-wrap items-center gap-3 ${notice.bad ? "is-bad" : ""}`}>
          <span className="flex-1 min-w-0 break-words">{notice.text}</span>
          {notice.done && <Button size="sm" variant="secondary" onClick={() => window.location.reload()}>Ekranı yenile</Button>}
        </div>
      )}
      {selected ? (
        <Section
          title={`${backupDate(selected.created_ms)} tarihli yedek`}
          desc={parts ? "Yedek sağlam. Geri dönersen neyin değişeceği aşağıda; istemediğin bölümün işaretini kaldır." : busy === "preview" ? "Yedek açılıyor ve denetleniyor…" : undefined}
          right={<Button size="md" variant="secondary" disabled={restoring} onClick={close}>Listeye dön</Button>}
        >
          {selected.complete === false && <p className="st-note is-warn mb-3">Bu yedek eksik alınmış. İçinde olmayanlar: {(selected.errors || []).join("; ")}</p>}
          {parts && (
            <>
              <div className="st-list">{parts.map((part) => <PartRow key={part.id} part={part} checked={chosen.includes(part.id)} disabled={restoring} onToggle={() => toggle(part.id)} />)}</div>
              <p className="mt-4 text-[13px] text-[var(--text-secondary)] max-w-[76ch]">Yedekte olmayan notlar, beceriler ve ayar dosyaları silinmez. Giriş parolası, sohbet klasörlerindeki dosyalar ve üretilen medya yedekte yoktur.</p>
              <div className="st-save">
                <span>{chosen.length} bölüm seçili</span>
                <Button size="md" variant="danger" disabled={!chosen.length || Boolean(busy)} onClick={restore}>{restoring ? "Geri yükleniyor…" : "Seçilenleri geri yükle"}</Button>
              </div>
            </>
          )}
        </Section>
      ) : backups?.length === 0 ? (
        <EmptyState icon={FolderArchive} title="Henüz yedek yok" desc="Minus her gün kendiliğinden bir tam yedek alır. İstersen şimdi de alabilirsin." />
      ) : backups ? (
        <div className="st-list">
          {backups.map((backup) => {
            const state = backupState(backup);
            return (
              <Row
                key={backup.name}
                title={backupDate(backup.created_ms)}
                meta={backup.files != null ? `${backup.files} dosya, ${backupSize(backup.bytes)}${backup.second_disk ? ", ikinci diskte" : ""}` : undefined}
                right={<><Tag tone={TONE[state.tone]} title={backup.errors?.length ? `Alınamayanlar: ${backup.errors.join("; ")}` : undefined}>{state.text}</Tag><Button size="md" variant="secondary" disabled={Boolean(busy)} onClick={() => open(backup)}>Geri yükle…</Button></>}
              />
            );
          })}
        </div>
      ) : (
        <Nothing>Yedekler okunuyor…</Nothing>
      )}
    </>
  );
}
