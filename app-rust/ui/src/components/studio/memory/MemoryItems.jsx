import React, { useCallback, useEffect, useMemo, useState } from "react";
import { Archive, Brain } from "lucide-react";
import { api } from "../../../api.js";
import { copyText } from "../../../utils/files/clipboard.js";
import { Button } from "../../common/ui.jsx";
import { SettingRow, ToggleSwitch } from "../common/SettingControls.jsx";
import { BulkBar, EmptyState, PageActions, SearchInput } from "../common/StudioPrimitives.jsx";
import MemoryRow from "./MemoryRow.jsx";

const STEP = 40;
const pathKey = (p) => String(p || "").trim().toLowerCase().replace(/\\/g, "/").replace(/\/+$/, "");
const folderName = (p) => String(p).split(/[\\/]/).filter(Boolean).pop() || p;

export default function MemoryItems({
  memData, memList, memCategories, memQ, setMemQ, memCat, setMemCat, memArchived, setMemArchived, selectedMems, setSelectedMems,
  newMem, setNewMem, addMemory, delMemory, archiveMemory, bulkDeleteMems, backupMemory, pruneMemory, onReloadMemory, toast, isBusy, learn, go,
}) {
  const [folder, setFolder] = useState("all");
  const [visible, setVisible] = useState(STEP);
  const [consolidating, setConsolidating] = useState(false);
  const stats = memData?.stats || {};

  const consolidate = async () => {
    if (consolidating) return;
    setConsolidating(true);
    try {
      const r = await api("/api/memory/consolidate", { method: "POST" });
      if (!r?.ok) return toast?.(r?.error || "Hafıza birleştirilemedi.", "err");
      const merged = Number(r.merged || 0);
      toast?.(merged > 0 ? `${merged} tekrar kayıt arşive kaldırıldı; hiçbiri silinmedi.` : "Tekrarlayan kayıt yok.");
      await onReloadMemory?.();
    } catch (e) {
      toast?.(e?.message || "Hafıza birleştirilemedi.", "err");
    } finally {
      setConsolidating(false);
    }
  };

  const counts = useMemo(() => Object.fromEntries((memData?.categories || []).filter((c) => c?.category).map((c) => [c.category, c.count ?? 0])), [memData]);
  const folders = useMemo(() => [...new Set([...(memData?.workspaces || []), ...memList.map((m) => m?.workspace)].map((w) => String(w || "").trim()).filter(Boolean))].sort((a, b) => a.localeCompare(b)), [memData?.workspaces, memList]);
  const shown = useMemo(() => (folder === "all" ? memList : memList.filter((m) => pathKey(m?.workspace) === (folder === "__global__" ? "" : pathKey(folder)))), [memList, folder]);
  const selected = useMemo(() => new Set(selectedMems), [selectedMems]);
  useEffect(() => setVisible(STEP), [memQ, memCat, memArchived, folder]);

  const toggle = useCallback((id, on) => setSelectedMems((prev) => (on ? [...prev, id] : prev.filter((x) => x !== id))), [setSelectedMems]);
  const copy = useCallback(async (text) => (await copyText(text)) && toast?.("Kopyalandı."), [toast]);
  const canAdd = !isBusy("addMem") && Boolean(newMem.content?.trim());
  const onEnter = (e) => e.key === "Enter" && canAdd && addMemory();

  return (
    <>
      <PageActions>
        <Button size="md" variant="secondary" data-testid="memory-consolidate-btn" disabled={consolidating} onClick={consolidate} title="Aynı bilgiyi tekrarlayan kayıtları arşive kaldırır">{consolidating ? "Birleştiriliyor…" : "Tekrarları birleştir"}</Button>
        <Button size="md" variant="secondary" disabled={isBusy("pruneMem")} onClick={pruneMemory} title="Uzun süredir kullanılmayan, önemi düşük kayıtları arşive kaldırır">Eskileri arşivle</Button>
        <Button size="md" variant="secondary" disabled={isBusy("backupMem")} onClick={backupMemory} title={`${(memData?.backups || []).length} yedek var`}>Yedekle</Button>
      </PageActions>

      <div className="flex flex-col gap-2.5">
        <input className="ui-input w-full !h-[46px] !text-[14.5px] !px-4" value={newMem.content} onChange={(e) => setNewMem({ ...newMem, content: e.target.value })} onKeyDown={onEnter} placeholder="Hatırlamasını istediğin bir şey yaz: “Kod yorumlarını Türkçe seviyorum”" aria-label="Yeni hafıza kaydı" />
        <div className="flex flex-wrap items-center gap-2">
          <select className="ui-input" value={newMem.category} onChange={(e) => setNewMem({ ...newMem, category: e.target.value })} aria-label="Kategori">
            {memCategories.map((c) => <option key={c} value={c}>{c}</option>)}
          </select>
          <input className="ui-input flex-1 min-w-[140px]" value={newMem.keywords} onChange={(e) => setNewMem({ ...newMem, keywords: e.target.value })} onKeyDown={onEnter} placeholder="Etiketler (isteğe bağlı)" aria-label="Etiketler" />
          <Button size="md" variant="primary" disabled={!canAdd} onClick={addMemory}>Hafızaya ekle</Button>
        </div>
      </div>

      {learn.known && (
        <div className="st-list">
          <SettingRow
            id="auto-learn"
            title="Sohbetten kendiliğinden öğren"
            desc={
              learn.enabled && !learn.hasKey ? (
                <>Bunun için Gemini ya da Cloudflare anahtarı gerekiyor. <button type="button" className="st-link underline" onClick={() => go("documents/source")}>Anahtarı ekle</button></>
              ) : learn.last?.status === "error" ? (
                `Son deneme olmadı: ${learn.last.reason}`
              ) : learn.last?.status === "ok" ? (
                `Kişisel bilgileri gizler. Son sohbetten ${learn.last.memories_added} kayıt, ${learn.last.edges_added} ilişki öğrendi.`
              ) : (
                "Konuşmalardan işe yarar bilgileri çıkarır, kişisel bilgileri gizler."
              )
            }
          >
            <ToggleSwitch label="Sohbetten kendiliğinden öğren" checked={learn.enabled} onChange={learn.toggle} />
          </SettingRow>
        </div>
      )}

      <div className="flex flex-col gap-1">
        <div className="flex flex-wrap items-center gap-2 mb-2">
          <SearchInput value={memQ} onChange={setMemQ} placeholder="Hafızada ara" className="flex-1 basis-56" />
          <select className="ui-input" value={memCat} onChange={(e) => setMemCat(e.target.value)} aria-label="Kategoriye göre süz">
            <option value="">Bütün kategoriler</option>
            {memCategories.map((c) => <option key={c} value={c}>{c}{counts[c] !== undefined ? ` (${counts[c]})` : ""}</option>)}
          </select>
          {folders.length > 0 && (
            <select className="ui-input" value={folder} onChange={(e) => setFolder(e.target.value)} aria-label="Klasöre göre süz">
              <option value="all">Her yer</option>
              <option value="__global__">Klasöre bağlı olmayanlar</option>
              {folders.map((w) => <option key={w} value={w}>{folderName(w)}</option>)}
            </select>
          )}
          <Button size="md" variant={memArchived ? "accentSoft" : "ghost"} aria-pressed={memArchived} data-setting="memory-archive-toggle" data-testid="memory-archive-toggle" onClick={() => setMemArchived((v) => !v)}><Archive className="w-4 h-4" /> Arşiv</Button>
        </div>
        <BulkBar count={selectedMems.length} total={memList.length} busy={isBusy("bulkMem")} onSelectAll={() => setSelectedMems(memList.map((m) => m.id))} onClear={() => setSelectedMems([])} onDelete={bulkDeleteMems} />
        {!shown.length ? (
          <EmptyState icon={Brain} title={memArchived ? "Arşiv boş" : memQ || memCat ? "Eşleşen kayıt yok" : "Hafıza boş"} desc={memArchived ? "Arşive kaldırdığın kayıtlar burada durur." : "Yukarıdan bir bilgi ekle ya da sohbet ettikçe öğrenmesini bekle."} />
        ) : (
          <div className="st-list">
            {shown.slice(0, visible).map((m) => <MemoryRow key={m.id} m={m} checked={selected.has(m.id)} picking={selectedMems.length > 0} onToggle={toggle} onCopy={copy} onArchive={archiveMemory} onDelete={delMemory} />)}
          </div>
        )}
        {visible < shown.length && <Button size="md" variant="secondary" className="self-center mt-3" onClick={() => setVisible((v) => v + STEP)}>Daha fazla göster ({shown.length - visible} kayıt daha)</Button>}
        {stats.size_mb !== undefined && <p className="mt-4 text-[12.5px] text-[var(--text-muted)]">{stats.sessions ?? 0} sohbet ve {stats.episodes ?? 0} sohbet özeti de saklanıyor. Hepsi {stats.size_mb} MB yer tutuyor.</p>}
      </div>
    </>
  );
}
