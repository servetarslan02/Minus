import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  Brain,
  Database,
  FolderArchive,
  GitBranch,
  Hash,
  History,
  MessageSquare,
  Plus,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import { api } from "../../api.js";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { BulkBar, EmptyState, SearchInput } from "./StudioPrimitives.jsx";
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
}) {
  const [copiedId, setCopiedId] = useState(null);
  const copyTimerRef = useRef(null);
  const [memSub, setMemSub] = useState("items");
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
  const handleListScroll = useCallback(
    (e) => {
      const el = e.currentTarget;
      if (el.scrollHeight - el.scrollTop - el.clientHeight < 320) {
        setVisibleCount((prev) => (prev < filteredMemList.length ? Math.min(filteredMemList.length, prev + VISIBLE_MEMS_STEP) : prev));
      }
    },
    [filteredMemList.length]
  );

  const kpis = [
    {
      icon: Brain,
      tone: "text-[var(--accent-text)] bg-[var(--accent-soft)] border-[var(--accent-border)]",
      label: "Aktif Hafıza",
      value: stats.memory_items ?? memList.length,
      sub: "kalıcı kayıt",
    },
    {
      icon: History,
      tone: "text-[var(--info-text)] bg-[var(--info-soft)] border-[var(--info-border)]",
      label: "Olay / Bölüm",
      value: stats.episodes ?? 0,
      sub: "sohbet özeti",
    },
    {
      icon: MessageSquare,
      tone: "text-[var(--success-text)] bg-[var(--success-soft)] border-[var(--success-border)]",
      label: "Kayıtlı Oturum",
      value: stats.sessions ?? 0,
      sub: "sohbet geçmişi",
    },
    {
      icon: Database,
      tone: "text-[var(--warning-text)] bg-[var(--warning-soft)] border-[var(--warning-border)]",
      label: "Veritabanı",
      value: `${stats.size_mb ?? 0} MB`,
      sub: `${(memData?.backups || []).length} yedek`,
    },
  ];

  return (
    <div className="h-full min-h-0 flex flex-col gap-3">
      {/* Metric Strip */}
      <div className="grid grid-cols-2 @3xl:grid-cols-4 gap-3 shrink-0">
        {kpis.map((k) => {
          const Icon = k.icon;
          return (
            <div
              key={k.label}
              className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] px-4 py-3.5 flex items-center gap-3.5"
            >
              <div
                className={`w-10 h-10 rounded-xl border flex items-center justify-center shrink-0 ${k.tone}`}
              >
                <Icon className="w-4 h-4" />
              </div>
              <div className="min-w-0">
                <div className="text-[11px] text-[var(--text-muted)] truncate">{k.label}</div>
                <div className="text-lg font-semibold tabular-nums leading-tight text-[var(--text-primary)] mt-0.5">
                  {k.value}
                </div>
                <div className="text-[10.5px] text-[var(--text-muted)] truncate mt-0.5">{k.sub}</div>
              </div>
            </div>
          );
        })}
      </div>

      {/* Alt Sekme Seçici */}
      <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
        <SegmentedControl
          value={memSub}
          onChange={setMemSub}
          options={[
            { value: "items", label: "Kayıtlar", icon: Brain },
            { value: "episodic", label: "Görev Geçmişi", icon: History },
            { value: "graph", label: "Bilgi Grafı (İlişkiler)", icon: GitBranch },
          ]}
        />
        {memSub === "episodic" && (
          <Button size="sm" variant="secondary" className="!h-8 !rounded-xl" onClick={loadEpisodicRuns}>
            <RotateCcw className="w-3.5 h-3.5" /> Yenile
          </Button>
        )}
        {memSub === "graph" && (
          <div className="flex items-center gap-2">
            <Button
              size="sm"
              variant={autoExtractEnabled ? "primary" : "secondary"}
              className="!h-8 !rounded-xl"
              onClick={toggleAutoExtract}
              title="Kişisel bilgileri gizleyerek sohbetlerden otomatik bilgi çıkarır"
            >
              <Sparkles className="w-3.5 h-3.5" />
              Oto-Çıkarım: {autoExtractEnabled ? "Açık" : "Kapalı"}
            </Button>
            <Button
              size="sm"
              variant={showHistory ? "primary" : "secondary"}
              className="!h-8 !rounded-xl"
              onClick={() => setShowHistory((v) => !v)}
            >
              <History className="w-3.5 h-3.5" />
              Geçmiş ({showHistory ? "Açık" : "Gizli"})
            </Button>
            <Button size="sm" variant="secondary" className="!h-8 !rounded-xl" onClick={loadGraph}>
              <RotateCcw className="w-3.5 h-3.5" /> Yenile
            </Button>
          </div>
        )}
      </div>

      {memSub === "episodic" && (
        <div
          data-testid="memory-episodic-panel"
          className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] flex flex-col overflow-hidden"
        >
          <div className="px-4 py-3 border-b border-[var(--border)] flex items-center justify-between gap-2 shrink-0">
            <div>
              <div className="text-[13px] font-medium text-[var(--text-primary)]">
                Epizodik Görev Geçmişi &amp; Prosedürel Beceri Dönüşümü
              </div>
              <div className="text-[11px] text-[var(--text-muted)]">
                Çok adımlı tamamlanan görevler otomatik kaydedilir; tek tıkla tekrar kullanılabilir @beceri taslağına dönüştürebilirsin.
              </div>
            </div>
            <Badge tone="neutral">{episodicRuns.length} görev</Badge>
          </div>
          <div className="flex-1 min-h-0 p-4 space-y-2.5 overflow-y-auto">
            {(memData?.episodes || []).map((ep) => (
              <details
                key={`ozet-${ep.id}`}
                data-testid="memory-episode"
                className="rounded-xl border border-[var(--border)] bg-[var(--bg-base)] px-3.5 py-3"
              >
                <summary className="cursor-pointer text-[13px] font-medium text-[var(--text-primary)] break-words">
                  {ep.title} <span className="text-[11px] font-normal text-[var(--text-muted)]">· sohbet özeti · {String(ep.created_at).slice(0, 10)}</span>
                </summary>
                <p className="mt-2 text-[11.5px] text-[var(--text-secondary)] whitespace-pre-wrap break-words">{ep.summary}</p>
              </details>
            ))}
            {episodicLoading ? (
              <div className="text-xs text-[var(--text-muted)] py-6 text-center">Yükleniyor...</div>
            ) : episodicRuns.length === 0 ? (
              <EmptyState
                icon={History}
                title="Henüz epizodik görev kaydı yok"
                desc="2 veya daha fazla araç kullanılan başarılı görevler tamamlandığında burada otomatik listelenir."
              />
            ) : (
              episodicRuns.map((run) => (
                <div
                  key={run.id}
                  className="rounded-xl border border-[var(--border)] bg-[var(--bg-base)] px-3.5 py-3 flex flex-col gap-2"
                >
                  <div className="flex items-start justify-between gap-3">
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium text-[var(--text-primary)] break-words">
                        {run.goal}
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5 mt-1">
                        <Badge tone={run.outcome === "success" ? "success" : "warning"}>
                          {run.outcome === "success" ? "Başarılı" : run.outcome}
                        </Badge>
                        {run.workspace ? (
                          <span className="text-[10.5px] font-mono text-[var(--text-muted)] truncate max-w-[260px]">
                            {run.workspace}
                          </span>
                        ) : (
                          <Badge tone="neutral">Global</Badge>
                        )}
                      </div>
                    </div>
                    <Button
                      size="xs"
                      variant="secondary"
                      data-testid="episodic-to-skill-btn"
                      disabled={convertingRunId === run.id}
                      onClick={() => handleConvertRunToSkill(run.id)}
                      className="shrink-0 !h-7 !rounded-lg"
                      title="Bu başarılı görev akışını skills/ klasörüne tekrar kullanılabilir @beceri olarak kaydet"
                    >
                      <Sparkles className="w-3 h-3" />
                      {convertingRunId === run.id ? "Dönüştürülüyor..." : "Beceriye Dönüştür"}
                    </Button>
                  </div>
                  {Array.isArray(run.tools_used) && run.tools_used.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1">
                      {run.tools_used.map((t, idx) => (
                        <span
                          key={`${run.id}-${t}-${idx}`}
                          className="text-[10.5px] font-mono px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border)] text-[var(--text-secondary)]"
                        >
                          {t}
                        </span>
                      ))}
                    </div>
                  )}
                  {run.lessons && (
                    <p className="text-[11.5px] text-[var(--text-secondary)] line-clamp-3 whitespace-pre-wrap">
                      {run.lessons}
                    </p>
                  )}
                </div>
              ))
            )}
          </div>
        </div>
      )}

      {memSub === "graph" && (
        <MemoryGraphSubTab
          edges={edges}
          newEdge={newEdge}
          setNewEdge={setNewEdge}
          addEdge={addEdge}
          deleteEdge={deleteEdge}
          graphQ={graphQ}
          setGraphQ={setGraphQ}
          lastExtract={lastExtract}
          graphMsg={graphMsg}
        />
      )}

      {/* Quick Capture Composer */}
      {memSub === "items" && (
      <>
      <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden shrink-0">
        <div className="h-[48px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <Sparkles className="w-4 h-4 text-[var(--accent-text)] shrink-0" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
              Hızlı Hafıza Kaydı
            </span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <Button
              size="sm"
              variant="secondary"
              className="!h-8 !rounded-xl"
              data-testid="memory-consolidate-btn"
              disabled={consolidating}
              onClick={handleConsolidate}
              title="Aynı bilgiyi tekrarlayan kayıtları arşive kaldır"
            >
              <Sparkles className="w-3.5 h-3.5" />
              {consolidating ? "Birleştiriliyor…" : "Birleştir"}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              className="!h-8 !rounded-xl"
              disabled={isBusy("backupMem")}
              onClick={backupMemory}
            >
              <FolderArchive className="w-3.5 h-3.5" />
              Yedekle
            </Button>
            <Button
              size="sm"
              variant="secondary"
              className="!h-8 !rounded-xl"
              disabled={isBusy("pruneMem")}
              onClick={pruneMemory}
              title="Önemi düşük ve uzun süredir kullanılmayan kayıtları arşive kaldır"
            >
              <Archive className="w-3.5 h-3.5" />
              Eskileri Arşivle
            </Button>
          </div>
        </div>

        <div className="p-4 space-y-3">
          {/* Category Pills for New Memory */}
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-[11px] font-medium text-[var(--text-muted)] mr-1">
              Kategori:
            </span>
            {memCategories.map((c) => {
              const active = newMem.category === c;
              return (
                <button
                  key={c}
                  type="button"
                  onClick={() => setNewMem({ ...newMem, category: c })}
                  className={`h-7 px-2.5 rounded-lg text-[11.5px] font-medium border inline-flex items-center transition cursor-pointer ${
                    active
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-code)]/70 border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {c}
                </button>
              );
            })}
          </div>

          {/* Content + Keywords + Submit */}
          <div className="grid grid-cols-1 @md:grid-cols-12 gap-2.5 items-center">
            <input
              value={newMem.content}
              onChange={(e) => setNewMem({ ...newMem, content: e.target.value })}
              onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("addMem") && newMem.content?.trim()) addMemory(); }}
              placeholder="Minus'un kalıcı olarak hatırlamasını istediğin bilgiyi yaz…"
              className="@md:col-span-7 ui-input !h-9 !rounded-xl text-xs"
            />
            <div className="@md:col-span-3 relative">
              <Hash className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" />
              <input
                value={newMem.keywords}
                onChange={(e) => setNewMem({ ...newMem, keywords: e.target.value })}
                onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("addMem") && newMem.content?.trim()) addMemory(); }}
                placeholder="etiket1, etiket2"
                className="w-full ui-input !h-9 !rounded-xl !pl-8 text-xs font-mono"
              />
            </div>
            <Button
              size="sm"
              variant="primary"
              className="@md:col-span-2 !h-9 !rounded-xl"
              disabled={isBusy("addMem") || !newMem.content?.trim()}
              onClick={addMemory}
            >
              <Plus className="w-3.5 h-3.5" />
              Kaydet
            </Button>
          </div>
        </div>
      </div>

      {/* Framed Memory Feed Workspace */}
      <div className="flex-1 min-h-0 flex flex-col rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
        {/* Search + Filter Header */}
        <div className="px-4 py-3 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 space-y-2.5 shrink-0">
          <div className="flex flex-wrap items-center gap-2.5">
            <SearchInput
              value={memQ}
              onChange={setMemQ}
              placeholder="Hafıza kayıtlarında veya anahtar kelimelerde ara…"
              className="flex-1 min-w-[220px]"
            />
            <Button
              size="sm"
              variant={memArchived ? "primary" : "secondary"}
              className="!h-8 !rounded-xl"
              data-testid="memory-archive-toggle"
              onClick={() => setMemArchived((v) => !v)}
            >
              <Archive className="w-3.5 h-3.5" /> Arşiv
            </Button>
            <Badge tone="neutral" className="tabular">{filteredMemList.length} kayıt</Badge>
          </div>

          {/* Proje / Global Kapsam Filtresi */}
          <div className="flex items-center gap-1.5 overflow-x-auto pb-0.5" data-testid="memory-workspace-filter">
            <span className="text-[11px] font-medium text-[var(--text-muted)] shrink-0 mr-0.5">Kapsam:</span>
            {[
              { id: "all", label: "Tümü" },
              { id: "__global__", label: "Global" },
              ...distinctWorkspaces.map((w) => ({
                id: w,
                label: String(w).split(/[\\/]/).filter(Boolean).pop() || w,
              })),
            ].map((opt) => {
              const active = wsFilter === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  title={opt.id === "all" || opt.id === "__global__" ? opt.label : opt.id}
                  onClick={() => setWsFilter(opt.id)}
                  className={`shrink-0 h-6 px-2 rounded-lg text-[11px] font-medium border inline-flex items-center transition cursor-pointer ${
                    active
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {opt.label}
                </button>
              );
            })}
          </div>

          <div className="flex items-center gap-1.5 overflow-x-auto pb-0.5">
            <button
              type="button"
              onClick={() => setMemCat("")}
              className={`shrink-0 h-7 px-2.5 rounded-lg text-[11.5px] font-medium border inline-flex items-center transition cursor-pointer ${
                !memCat
                  ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                  : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
              }`}
            >
              Tümü
            </button>
            {memCategories.map((c) => {
              const active = memCat === c;
              const cnt = catCounts[c];
              return (
                <button
                  key={c}
                  type="button"
                  onClick={() => setMemCat(active ? "" : c)}
                  className={`shrink-0 h-7 px-2.5 rounded-lg text-[11.5px] font-medium border inline-flex items-center gap-1.5 transition cursor-pointer ${
                    active
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <span>{c}</span>
                  {cnt !== undefined && (
                    <span className="text-[10px] font-mono tabular opacity-75">{cnt}</span>
                  )}
                </button>
              );
            })}
          </div>
        </div>

        {/* Bulk Selection Bar */}
        {selectedMems.length > 0 && (
          <div className="px-4 pt-3 shrink-0">
            <BulkBar
              count={selectedMems.length}
              total={memList.length}
              busy={isBusy("bulkMem")}
              onSelectAll={() => setSelectedMems(memList.map((m) => m.id))}
              onClear={() => setSelectedMems([])}
              onDelete={bulkDeleteMems}
            />
          </div>
        )}

        {/* Memory List */}
        <div onScroll={handleListScroll} className="flex-1 min-h-0 p-4 space-y-2.5 overflow-y-auto">
          {filteredMemList.length === 0 ? (
            <EmptyState
              icon={Brain}
              title={memArchived ? "Arşiv boş" : "Hafıza kaydı bulunamadı"}
              desc="Filtreni temizleyebilir veya yukarıdan yeni bir kalıcı bilgi ekleyebilirsin."
            />
          ) : (
            <>
              {visibleMems.map((m) => (
                <MemoryRow
                  key={m.id}
                  m={m}
                  checked={selectedSet.has(m.id)}
                  isCopied={copiedId === m.id}
                  onToggle={toggleSelectMem}
                  onCopy={copyContent}
                  onArchive={archiveMemory}
                  onDelete={delMemory}
                />
              ))}
              {visibleCount < filteredMemList.length && (
                <div className="pt-1 pb-2 flex justify-center">
                  <Button
                    size="xs"
                    variant="secondary"
                    onClick={() => setVisibleCount((prev) => Math.min(filteredMemList.length, prev + VISIBLE_MEMS_STEP))}
                    className="!h-8 !rounded-xl"
                  >
                    Daha fazla yükle ({visibleMems.length} / {filteredMemList.length})
                  </Button>
                </div>
              )}
            </>
          )}
        </div>
      </div>
      </>
      )}
    </div>
  );
}
