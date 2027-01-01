import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api.js";
import { Button } from "../ui.jsx";
import { PanelMenu } from "../SidePanel.jsx";
import { Choices, Empty, Facts, Field, Group, Page } from "../settings/kit.jsx";
import { BulkBar, SearchInput } from "./StudioPrimitives.jsx";
import MemoryGraphSubTab from "./MemoryGraphSubTab.jsx";
import MemoryRow from "./MemoryRow.jsx";

const INITIAL_VISIBLE_MEMS = 40;
const VISIBLE_MEMS_STEP = 40;

export default function MemoryTab({
  memData,
  memList,
  memCategories,
  memQ,
  setMemQ,
  memCat,
  setMemCat,
  memArchived,
  setMemArchived,
  selectedMems,
  setSelectedMems,
  newMem,
  setNewMem,
  addMemory,
  delMemory,
  archiveMemory,
  bulkDeleteMems,
  backupMemory,
  pruneMemory,
  onReloadMemory,
  toast,
  isBusy,
  part,
}) {
  const [copiedId, setCopiedId] = useState(null);
  const copyTimerRef = useRef(null);
  const [memSub, setMemSub] = useState(part || "items");
  useEffect(() => {
    if (part) setMemSub(part);
  }, [part]);
  const [wsFilter, setWsFilter] = useState("all");
  const [consolidating, setConsolidating] = useState(false);
  const [episodicRuns, setEpisodicRuns] = useState([]);
  const [episodicLoading, setEpisodicLoading] = useState(false);
  const [convertingRunId, setConvertingRunId] = useState(null);

  const loadEpisodicRuns = useCallback(async () => {
    setEpisodicLoading(true);
    try {
      const r = await api("/api/memory/episodic?limit=60");
      setEpisodicRuns(Array.isArray(r?.runs) ? r.runs : []);
    } catch (e) {
      toast?.(e?.message || "Görev geçmişi yüklenemedi.", "err");
    } finally {
      setEpisodicLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    if (memSub === "episodic") {
      loadEpisodicRuns();
    }
  }, [memSub, loadEpisodicRuns]);

  const handleConvertRunToSkill = async (runId) => {
    if (convertingRunId != null) return;
    setConvertingRunId(runId);
    try {
      const r = await api(`/api/memory/episodic/${encodeURIComponent(runId)}/to-skill`, {
        method: "POST",
      });
      if (r?.ok) {
        toast?.(`Prosedürel beceri oluşturuldu: @${r.skill_name}`);
      } else {
        toast?.(r?.error || "Beceriye dönüştürme başarısız.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Beceriye dönüştürme hatası.", "err");
    } finally {
      setConvertingRunId(null);
    }
  };

  const handleConsolidate = async () => {
    if (consolidating) return;
    setConsolidating(true);
    try {
      const r = await api("/api/memory/consolidate", { method: "POST" });
      if (r?.ok) {
        const merged = Number(r.merged || 0);
        toast?.(
          merged > 0
            ? `${merged} tekrar kayıt arşive kaldırıldı; hiçbiri silinmedi.`
            : "Tekrarlayan kayıt yok."
        );
        await onReloadMemory?.();
      } else {
        toast?.(r?.error || "Hafıza birleştirme başarısız.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Hafıza birleştirme hatası.", "err");
    } finally {
      setConsolidating(false);
    }
  };
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);
  const [visibleCount, setVisibleCount] = useState(INITIAL_VISIBLE_MEMS);
  const [edges, setEdges] = useState([]);
  const [graphQ, setGraphQ] = useState("");
  const [showHistory, setShowHistory] = useState(false);
  const [newEdge, setNewEdge] = useState({ subject: "", predicate: "", object: "" });
  const [autoExtractEnabled, setAutoExtractEnabled] = useState(true);
  const [lastExtract, setLastExtract] = useState(null);
  const [graphMsg, setGraphMsg] = useState("");
  const stats = memData?.stats || {};

  const graphReqSeqRef = useRef(0);

  const loadGraph = useCallback(async () => {
    const seq = ++graphReqSeqRef.current;
    try {
      const qs = new URLSearchParams({
        q: graphQ.trim(),
        include_history: showHistory ? "1" : "0",
        limit: "80",
      });
      const r = await api(`/api/memory/graph?${qs.toString()}`);
      if (seq !== graphReqSeqRef.current) return;
      setEdges(r.edges || []);
    } catch (err) {
      if (seq === graphReqSeqRef.current) {
        setGraphMsg(`Bilgi grafı yüklenemedi: ${err.message}`);
      }
    }
  }, [graphQ, showHistory]);

  const loadAutoExtractCfg = useCallback(async () => {
    try {
      const r = await api("/api/memory/auto-extract/config");
      if (r.ok) {
        setAutoExtractEnabled(Boolean(r.enabled));
        setLastExtract(r.last || null);
      }
    } catch (err) {
      setGraphMsg(`Otomatik çıkarım ayarı okunamadı: ${err?.message || "Ağ hatası"}`);
    }
  }, []);

  useEffect(() => {
    if (memSub !== "graph" || document.hidden) return;
    const t = setTimeout(() => {
      loadGraph();
    }, 150);
    return () => clearTimeout(t);
  }, [memSub, loadGraph]);

  useEffect(() => {
    if (memSub !== "graph" || document.hidden) return;
    loadAutoExtractCfg();
  }, [memSub, loadAutoExtractCfg]);

  const toggleAutoExtract = async () => {
    const next = !autoExtractEnabled;
    setAutoExtractEnabled(next);
    try {
      await api("/api/memory/auto-extract/config", {
        method: "POST",
        body: JSON.stringify({ enabled: next }),
      });
      setGraphMsg(next ? "Otomatik bilgi çıkarımı açıldı (kişisel veriler gizlenir)." : "Otomatik bilgi çıkarımı kapatıldı.");
    } catch (err) {
      setAutoExtractEnabled(!next);
      setGraphMsg(`Ayar güncellenemedi: ${err.message}`);
    }
  };

  const addEdge = async (e) => {
    e.preventDefault();
    if (!newEdge.subject.trim() || !newEdge.predicate.trim() || !newEdge.object.trim()) return;
    try {
      const r = await api("/api/memory/graph", {
        method: "POST",
        body: JSON.stringify(newEdge),
      });
      if (r.ok) {
        setGraphMsg(
          r.superseded > 0
            ? `Eklendi (${r.superseded} eski çelişen kayıt güncellendi).`
            : "Bilgi grafına eklendi."
        );
        setNewEdge({ subject: "", predicate: "", object: "" });
        loadGraph();
      } else {
        setGraphMsg(r.error || "Hata");
      }
    } catch (err) {
      setGraphMsg(`Hata: ${err.message}`);
    }
  };

  const deleteEdge = async (id) => {
    const ok = await confirmAction({
      title: "Bağlantıyı Sil",
      description: "Bu bilgi grafı bağlantısını silmek istediğinize emin misiniz?",
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    try {
      await api(`/api/memory/graph/${encodeURIComponent(id)}`, { method: "DELETE" });
      loadGraph();
    } catch (err) {
      setGraphMsg(`Hata: ${err.message}`);
    }
  };

  const selectedSet = useMemo(() => new Set(selectedMems), [selectedMems]);

  const catCounts = useMemo(() => {
    const map = {};
    (memData?.categories || []).forEach((c) => {
      if (typeof c === "object" && c?.category) {
        map[c.category] = c.count ?? 0;
      }
    });
    return map;
  }, [memData]);

  const distinctWorkspaces = useMemo(() => {
    const set = new Set();
    (memData?.workspaces || []).forEach((w) => {
      const s = String(w || "").trim();
      if (s) set.add(s);
    });
    memList.forEach((m) => {
      const s = String(m?.workspace || "").trim();
      if (s) set.add(s);
    });
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [memData?.workspaces, memList]);

  const filteredMemList = useMemo(() => {
    if (wsFilter === "all") return memList;
    if (wsFilter === "__global__") {
      return memList.filter((m) => !String(m?.workspace || "").trim());
    }
    const target = wsFilter.trim().toLowerCase().replace(/\\/g, "/").replace(/\/+$/, "");
    return memList.filter(
      (m) =>
        String(m?.workspace || "")
          .trim()
          .toLowerCase()
          .replace(/\\/g, "/")
          .replace(/\/+$/, "") === target
    );
  }, [memList, wsFilter]);

  useEffect(() => {
    setVisibleCount(INITIAL_VISIBLE_MEMS);
  }, [memQ, memCat, memArchived, wsFilter]);

  const toggleSelectMem = useCallback(
    (id, val) => {
      setSelectedMems((prev) => (val ? [...prev, id] : prev.filter((x) => x !== id)));
    },
    [setSelectedMems]
  );

  const copyContent = useCallback((id, text) => {
    try {
      navigator.clipboard?.writeText(text || "")?.catch?.(() => {});
      setCopiedId(id);
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => setCopiedId((prev) => (prev === id ? null : prev)), 1400);
    } catch {}
  }, []);

  const visibleMems = useMemo(() => filteredMemList.slice(0, visibleCount), [filteredMemList, visibleCount]);

  const tail = (opt) => String(opt).split(/[\\/]/).filter(Boolean).pop() || opt;
  return (
    <Page
      title="Hafıza"
      desc="Asistanın sohbetler arasında hatırladıkları."
      actions={<Choices label="Bölüm" value={memSub} onChange={setMemSub} options={[{ value: "items", label: "Kayıtlar" }, { value: "episodic", label: "Görevler" }, { value: "graph", label: "İlişkiler" }]} />}
    >
      {memSub === "items" && (
        <>
          <Facts
            items={[
              ["Kayıt", stats.memory_items ?? memList.length],
              ["Sohbet özeti", stats.episodes ?? 0],
              ["Sohbet", stats.sessions ?? 0],
              ["Boyut", `${stats.size_mb ?? 0} MB`],
              ["Yedek", (memData?.backups || []).length],
            ]}
          />
          <Group title="Bilgi ekle">
            <div className="set-form" data-setting="memory-add">
              <Field label="Hatırlanacak bilgi" span={12}>
                <input
                  value={newMem.content}
                  onChange={(e) => setNewMem({ ...newMem, content: e.target.value })}
                  onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("addMem") && newMem.content?.trim()) addMemory(); }}
                  placeholder="Örneğin: Oyunun ana karakterinin adı Ayça"
                  className="ui-input"
                />
              </Field>
              <Field label="Kategori" span={4}>
                <select value={newMem.category} onChange={(e) => setNewMem({ ...newMem, category: e.target.value })} className="ui-input">
                  {memCategories.map((c) => <option key={c}>{c}</option>)}
                </select>
              </Field>
              <Field label="Etiketler" span={6}>
                <input value={newMem.keywords} onChange={(e) => setNewMem({ ...newMem, keywords: e.target.value })} onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("addMem") && newMem.content?.trim()) addMemory(); }} placeholder="virgülle ayır" className="ui-input" />
              </Field>
              <div data-span={2} className="flex justify-end">
                <Button variant="primary" className="!h-[34px]" disabled={isBusy("addMem") || !newMem.content?.trim()} onClick={addMemory}>Ekle</Button>
              </div>
            </div>
          </Group>

          <Group
            title={memArchived ? "Arşiv" : "Kayıtlar"}
            note={`${filteredMemList.length} kayıt`}
            actions={
              <>
                <SearchInput value={memQ} onChange={setMemQ} placeholder="Hafızada ara" className="w-52" />
                <span className="inline-flex" data-setting="memory-care">
                <PanelMenu
                  label="Hafıza işlemleri"
                  items={[
                    { id: "arsiv", label: "Arşivi göster", checked: memArchived, onSelect: () => setMemArchived((v) => !v) },
                    null,
                    { id: "birlestir", label: consolidating ? "Birleştiriliyor" : "Tekrarlananları birleştir", disabled: consolidating, onSelect: handleConsolidate },
                    { id: "eski", label: "Eskileri arşivle", disabled: isBusy("pruneMem"), onSelect: pruneMemory },
                    { id: "yedek", label: "Hafızayı yedekle", disabled: isBusy("backupMem"), onSelect: backupMemory },
                  ]}
                />
                </span>
              </>
            }
          >
            <div className="flex flex-wrap items-center gap-2 py-3" data-setting="memory-list">
              <select aria-label="Kategori" value={memCat} onChange={(e) => setMemCat(e.target.value)} className="ui-input !h-8 !w-auto !py-0">
                <option value="">Bütün kategoriler</option>
                {memCategories.map((c) => <option key={c} value={c}>{c}{catCounts[c] !== undefined ? ` (${catCounts[c]})` : ""}</option>)}
              </select>
              <select aria-label="Proje" data-testid="memory-workspace-filter" value={wsFilter} onChange={(e) => setWsFilter(e.target.value)} className="ui-input !h-8 !w-auto !py-0">
                <option value="all">Bütün projeler</option>
                <option value="__global__">Her yerde geçerli</option>
                {distinctWorkspaces.map((w) => <option key={w} value={w} title={w}>{tail(w)}</option>)}
              </select>
              {(memCat || wsFilter !== "all" || memQ) && <Button variant="ghost" onClick={() => { setMemCat(""); setWsFilter("all"); setMemQ(""); }}>Filtreyi temizle</Button>}
            </div>
            <BulkBar count={selectedMems.length} total={memList.length} busy={isBusy("bulkMem")} onSelectAll={() => setSelectedMems(memList.map((m) => m.id))} onClear={() => setSelectedMems([])} onDelete={bulkDeleteMems} />
            {filteredMemList.length === 0 ? (
              <Empty title={memArchived ? "Arşiv boş" : memQ || memCat ? "Eşleşen kayıt yok" : "Henüz kayıt yok"} desc={memArchived ? "" : "Asistan önemli bulduklarını kendisi de ekler."} />
            ) : (
              <div className="set-items">
                {visibleMems.map((m) => (
                  <MemoryRow key={m.id} m={m} checked={selectedSet.has(m.id)} isCopied={copiedId === m.id} onToggle={toggleSelectMem} onCopy={copyContent} onArchive={archiveMemory} onDelete={delMemory} />
                ))}
              </div>
            )}
            {visibleCount < filteredMemList.length && (
              <div className="flex justify-center pt-4">
                <Button onClick={() => setVisibleCount((n) => n + VISIBLE_MEMS_STEP)}>{filteredMemList.length - visibleCount} kayıt daha</Button>
              </div>
            )}
          </Group>
        </>
      )}

      {memSub === "episodic" && (
        <Group title="Biten görevler" note="İki ya da daha çok araç kullanılan işler burada birikir" actions={<Button onClick={loadEpisodicRuns}>Yenile</Button>}>
          <div data-testid="memory-episodic-panel" data-setting="memory-runs">
            {episodicLoading && episodicRuns.length === 0 && <p className="set-note py-4">Yükleniyor</p>}
            {episodicRuns.map((run) => (
              <div key={run.id} className="set-row">
                <div className="set-row-text !max-w-[60ch]">
                  <div className="set-row-title break-words">{run.goal}</div>
                  <div className="set-row-desc break-words">
                    {[run.outcome === "success" ? "" : run.outcome, run.workspace ? tail(run.workspace) : "", (run.tools_used || []).join(", ")].filter(Boolean).join(". ")}
                  </div>
                  {run.lessons && <div className="set-row-desc whitespace-pre-wrap line-clamp-3">{run.lessons}</div>}
                </div>
                <Button data-testid="episodic-to-skill-btn" disabled={convertingRunId === run.id} title="Bu işi tekrar kullanılabilir beceri olarak kaydet" onClick={() => handleConvertRunToSkill(run.id)}>
                  {convertingRunId === run.id ? "Kaydediliyor" : "Beceri yap"}
                </Button>
              </div>
            ))}
            {!episodicLoading && episodicRuns.length === 0 && <Empty title="Henüz biten görev yok" />}
          </div>
          {(memData?.episodes || []).length > 0 && <h3 className="pt-7 pb-2 text-[13.5px] font-semibold">Sohbet özetleri</h3>}
          {(memData?.episodes || []).map((ep) => (
            <details key={`ozet-${ep.id}`} data-testid="memory-episode" className="border-t border-[var(--border-subtle)] py-2.5">
              <summary className="cursor-pointer break-words">{ep.title} <span className="set-note">{String(ep.created_at).slice(0, 10)}</span></summary>
              <p className="mt-2 max-w-[75ch] whitespace-pre-wrap break-words text-[12.5px] leading-5 text-[var(--text-secondary)]">{ep.summary}</p>
            </details>
          ))}
        </Group>
      )}

      {memSub === "graph" && (
        <MemoryGraphSubTab edges={edges} newEdge={newEdge} setNewEdge={setNewEdge} addEdge={addEdge} deleteEdge={deleteEdge} graphQ={graphQ} setGraphQ={setGraphQ} lastExtract={lastExtract} graphMsg={graphMsg} autoExtract={autoExtractEnabled} onToggleAutoExtract={toggleAutoExtract} showHistory={showHistory} onToggleHistory={() => setShowHistory((v) => !v)} onReload={loadGraph} />
      )}
    </Page>
  );
}
