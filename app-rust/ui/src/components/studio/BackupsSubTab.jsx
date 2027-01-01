import React, { useEffect, useRef, useState } from "react";
import { ArchiveRestore, FolderArchive, RefreshCw, TriangleAlert } from "lucide-react";
import { api, apiOk } from "../../api.js";
import { confirmAction } from "../../utils/confirmDialog.js";
import { backupDate, backupSize, backupState, defaultParts, partChanges, restoreQuestion, restoreResult } from "../../utils/backups.js";
import { Badge, Button } from "../ui.jsx";
import { Checkbox, EmptyState } from "./StudioPrimitives.jsx";

const EFFECTS = [
  { key: "lost", text: "silinecek", color: "var(--danger-text)" },
  { key: "changed", text: "yedekteki hâline dönecek", color: "var(--warning-text)" },
  { key: "returned", text: "geri gelecek", color: "var(--success-text)" },
  { key: "replaced", text: "yardımcı veritabanı karşılaştırılmadan bütünüyle değişecek", color: "var(--text-secondary)" },
  { key: "unreadable", text: "dosyanın bugünkü hâli okunamıyor, yedektekiyle değişecek", color: "var(--warning-text)" },
];

function PartRow({ part, checked, disabled, onToggle }) {
  const changes = partChanges(part);
  return (
    <div className="px-4 py-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
      <div className="flex items-center gap-2.5">
        <Checkbox checked={checked} onChange={() => !disabled && onToggle()} label={`${part.label} bölümünü seç`} />
        <span className="text-xs font-semibold text-[var(--text-primary)]">{part.label}</span>
        {!changes && <span className="text-[11px] text-[var(--text-muted)]">Fark görünmüyor</span>}
      </div>
      {EFFECTS.filter(({ key }) => part[key]?.count > 0).map(({ key, text, color }) => (
        <details key={key} className="mt-2 ml-6 text-[11.5px]">
          <summary className="cursor-pointer" style={{ color }}>
            {part[key].count} {text}
          </summary>
          <ul className="mt-1 ml-4 list-disc text-[var(--text-secondary)] break-words">
            {part[key].names.map((name, i) => <li key={i}>{name}</li>)}
            {part[key].count > part[key].names.length && <li>ve {part[key].count - part[key].names.length} tane daha</li>}
          </ul>
        </details>
      ))}
      {part.secrets_to_reenter > 0 && (
        <div className="mt-2 ml-6 text-[11.5px] text-[var(--warning-text)]">
          {part.secrets_to_reenter} anahtar yedekte saklanmaz, yeniden girmen gerekecek.
        </div>
      )}
    </div>
  );
}

/** Yedek listesi, geri yüklenirse neyin değişeceği ve onaylı geri yükleme. */
export default function BackupsSubTab({ backupAll, message, refreshKey }) {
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
  }, [refreshKey]);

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
      title: "Yedeği Geri Yükle",
      description: restoreQuestion(selected, parts, chosen),
      confirmText: "Geri Yükle",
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
    <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 @3xl:grid-cols-12">
      <div className="@3xl:col-span-4 min-h-0 border-b @3xl:border-b-0 @3xl:border-r border-[var(--border-subtle)] bg-[var(--bg-canvas)]/30 flex flex-col">
        <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
          <span className="text-xs font-semibold text-[var(--text-primary)]">Yedekler</span>
          <div className="flex items-center gap-1.5">
            <Button size="xs" variant="secondary" onClick={load} title="Listeyi yenile" aria-label="Listeyi yenile" className="!h-8 !w-8 !p-0 !rounded-xl">
              <RefreshCw className="w-3.5 h-3.5" />
            </Button>
            <Button size="xs" variant="primary" disabled={Boolean(busy)} onClick={backupAll} className="!h-8 !rounded-xl">
              <FolderArchive className="w-3.5 h-3.5" /> Yedek Al
            </Button>
          </div>
        </div>
        <div className="flex-1 min-h-0 overflow-y-auto p-2.5 space-y-1">
          {backups?.length === 0 && (
            <EmptyState icon={FolderArchive} title="Henüz yedek yok" desc="Minus her gün kendiliğinden bir tam yedek alır. İstersen şimdi de alabilirsin." />
          )}
          {(backups || []).map((backup) => {
            const state = backupState(backup);
            const active = selected?.name === backup.name;
            return (
              <button
                key={backup.name}
                type="button"
                disabled={restoring}
                onClick={() => open(backup)}
                title={backup.errors?.length ? `Alınamayanlar: ${backup.errors.join("; ")}` : undefined}
                className={`w-full text-left px-3 py-2.5 rounded-xl transition cursor-pointer flex items-center justify-between gap-2 ${
                  active
                    ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                }`}
              >
                <span className="min-w-0">
                  <span className="block text-xs font-medium truncate">{backupDate(backup.created_ms)}</span>
                  {backup.files != null && (
                    <span className="block text-[10.5px] tabular text-[var(--text-muted)]">
                      {backup.files} dosya · {backupSize(backup.bytes)}{backup.second_disk ? " · ikinci diskte" : ""}
                    </span>
                  )}
                </span>
                <Badge tone={state.tone}>{state.text}</Badge>
              </button>
            );
          })}
        </div>
      </div>

      <div className="@3xl:col-span-8 min-h-0 flex flex-col">
        <div className="flex-1 min-h-0 overflow-y-auto p-4 space-y-2.5">
          {message && (
            <div className="px-4 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--accent-border)] text-xs text-[var(--accent-text)] break-words">
              {message}
            </div>
          )}
          {notice && (
            <div
              role="status"
              className="px-4 py-3 rounded-xl border text-xs leading-relaxed break-words flex flex-wrap items-center justify-between gap-2"
              style={notice.bad
                ? { background: "var(--danger-soft)", borderColor: "var(--danger-border)", color: "var(--danger-text)" }
                : { background: "var(--success-soft)", borderColor: "var(--success-border)", color: "var(--success-text)" }}
            >
              <span className="flex-1 min-w-[200px]">{notice.text}</span>
              {notice.done && (
                <Button size="xs" variant="secondary" onClick={() => window.location.reload()} className="!h-8 !rounded-xl">
                  Ekranı Yenile
                </Button>
              )}
            </div>
          )}
          {!selected && !notice && (
            <EmptyState icon={ArchiveRestore} title="Soldan bir yedek seç" desc="Geri yüklemeden önce neyin silineceğini, değişeceğini ve geri geleceğini burada görürsün." />
          )}
          {busy === "preview" && <div className="text-xs text-[var(--text-muted)]">Yedek açılıyor ve denetleniyor…</div>}
          {parts && (
            <>
              <div className="text-xs text-[var(--text-secondary)] leading-relaxed">
                Yedek sağlam. {backupDate(selected.created_ms)} tarihli bu yedeğe dönersen şunlar olur:
              </div>
              {selected.complete === false && (
                <div className="flex items-start gap-2 text-[11.5px] text-[var(--warning-text)]">
                  <TriangleAlert className="w-3.5 h-3.5 mt-0.5 shrink-0" />
                  <span className="min-w-0 break-words">Bu yedek eksik alınmış. İçinde olmayanlar: {(selected.errors || []).join("; ")}</span>
                </div>
              )}
              {parts.map((part) => (
                <PartRow key={part.id} part={part} checked={chosen.includes(part.id)} disabled={restoring} onToggle={() => toggle(part.id)} />
              ))}
              <div className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                Yedekte olmayan notlar, beceriler ve ayar dosyaları silinmez. Giriş parolası, sohbet klasörlerindeki dosyalar ve üretilen medya yedekte yoktur.
              </div>
            </>
          )}
        </div>
        {parts && (
          <div className="px-4 py-2.5 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex flex-wrap items-center justify-between gap-2 shrink-0">
            <span className="text-[11px] text-[var(--text-muted)]">{chosen.length} bölüm seçili</span>
            <Button size="sm" variant="danger" disabled={!chosen.length || Boolean(busy)} onClick={restore} className="!h-8 !rounded-xl">
              <ArchiveRestore className="w-3.5 h-3.5" />
              {restoring ? "Geri yükleniyor…" : "Seçilenleri Geri Yükle"}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
