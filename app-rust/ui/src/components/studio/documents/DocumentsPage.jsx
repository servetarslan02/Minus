import React, { useCallback, useEffect, useState } from "react";
import { FileSearch } from "lucide-react";
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import DocumentAdd from "./DocumentAdd.jsx";
import DocumentSource from "./DocumentSource.jsx";
import { EmptyState, Nothing, SearchInput, Tabs } from "../common/StudioPrimitives.jsx";

const fileName = (p) => String(p).split(/[\\/]/).filter(Boolean).pop() || p;

function Find({ stats, toast, onAdd }) {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState(null);
  const [busy, setBusy] = useState(false);
  const runSearch = async () => {
    if (!query.trim() || busy) return;
    setBusy(true);
    try {
      const r = await api("/api/rag/search", { method: "POST", body: JSON.stringify({ query: query.trim(), limit: 6 }) });
      setHits(r.hits || []);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy(false);
    }
  };
  const docs = stats?.stats?.documents ?? 0;
  if (stats && !docs) return <EmptyState icon={FileSearch} title="Henüz belge eklemedin" desc="Klasörünü ya da dosyanı ekle; asistan sorularını yanıtlarken içlerinde arasın." action={<Button size="md" variant="primary" onClick={onAdd}>Belge ekle</Button>} />;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex gap-2">
        <SearchInput value={query} onChange={setQuery} placeholder="Belgelerde ara" className="flex-1 !h-[46px]" onKeyDown={(e) => e.key === "Enter" && runSearch()} />
        <Button size="md" variant="primary" className="!h-[46px] !px-5" disabled={busy || !query.trim()} onClick={runSearch}>{busy ? "Aranıyor…" : "Ara"}</Button>
      </div>
      <p className="text-[12.5px] text-[var(--text-muted)] tabular">{docs.toLocaleString("tr-TR")} belge, {(stats?.stats?.chunks ?? 0).toLocaleString("tr-TR")} metin parçası</p>
      {hits && !hits.length && <Nothing>Bununla ilgili bir şey bulunamadı.</Nothing>}
      <div className="st-list">
        {(hits || []).map((h, i) => {
          const path = h.doc_path || h.path || "Belge";
          return (
            <article key={h.id ?? `${path}:${h.chunk_index ?? i}`} className="py-4">
              <h4 className="text-[14px] font-[550]" title={path}>{fileName(path)}</h4>
              <p className="mt-1 text-[13.5px] leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap break-words line-clamp-6">{h.content || h.text || "(boş)"}</p>
            </article>
          );
        })}
      </div>
    </div>
  );
}

export default function DocumentsPage({ place, toast, tick }) {
  const [tab, setTab] = useState(["add", "source"].includes(place.sub) ? place.sub : "find");
  const [stats, setStats] = useState(null);
  const [config, setConfig] = useState(null);
  const loadStats = useCallback(async () => {
    try {
      const [r, c] = await Promise.all([api("/api/rag/stats"), api("/api/rag/embed/config").catch(() => null)]);
      setStats(r);
      if (c?.ok) setConfig({ ...c, provider: c.provider || "auto" });
    } catch (e) {
      toast?.(e.message, "err");
    }
  }, [toast]);
  useEffect(() => {
    loadStats();
  }, [loadStats, tick]);
  return (
    <>
      <Tabs value={tab} onChange={setTab} label="Belgeler" options={[{ value: "find", label: "Ara" }, { value: "add", label: "Belge ekle" }, { value: "source", label: "Arama kaynağı" }]} />
      {tab === "find" && <Find stats={stats} toast={toast} onAdd={() => setTab("add")} />}
      {tab === "add" && <DocumentAdd toast={toast} loadStats={loadStats} />}
      {tab === "source" && <DocumentSource stats={stats} config={config} loadStats={loadStats} toast={toast} />}
    </>
  );
}
