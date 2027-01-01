import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import {
  Database,
  Search,
  FileText,
  RefreshCw,
  Play,
  Square,
} from "lucide-react";
import { api } from "../../api.js";
import { Panel, Badge, Button, StatusDot } from "../ui.jsx";
import V4RagEmbedConfigCard from "./V4RagEmbedConfigCard.jsx";
import V4RagIngestPanel from "./V4RagIngestPanel.jsx";

export default function V4RagTab({ toast, refreshTick, onStatusChange }) {
  const [stats, setStats] = useState(null);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState([]);
  const [searchMeta, setSearchMeta] = useState(null);

  const [folderPath, setFolderPath] = useState("");
  const [filePath, setFilePath] = useState("");
  const [inlinePath, setInlinePath] = useState("hizli-not.md");
  const [inlineText, setInlineText] = useState("");
  const [ingestMode, setIngestMode] = useState("folder");
  const [busy, setBusy] = useState({});
  const [lastLog, setLastLog] = useState("");
  const [embedCfg, setEmbedCfg] = useState({
    provider: "auto",
    api_url: "https://generativelanguage.googleapis.com/v1beta/openai/embeddings",
    model: "gemini-embedding-2",
    cf_model: "@cf/qwen/qwen3-embedding-0.6b",
    api_key: "",
    has_api_key: false,
    api_key_masked: "",
    gemini_env_keys_count: 0,
    cloudflare_env_ready: false,
  });
  const [embedTest, setEmbedTest] = useState(null);
  const ingestAbortRef = useRef(null);
  const archiveAbortRef = useRef(null);

  useEffect(() => () => {
    ingestAbortRef.current?.abort();
    archiveAbortRef.current?.abort();
  }, []);

  const loadStats = async () => {
    try {
      const [r, c] = await Promise.all([
        api("/api/rag/stats"),
        api("/api/rag/embed/config").catch(() => null),
      ]);
      setStats(r);
      if (c?.ok) {
        setEmbedCfg((prev) => ({
          ...prev,
          provider: c.provider || "auto",
          api_url: c.api_url || prev.api_url,
          model: c.model || prev.model,
          cf_model: c.cf_model || prev.cf_model,
          has_api_key: !!c.has_api_key,
          api_key_masked: c.api_key_masked || "",
          gemini_env_keys_count: c.gemini_env_keys_count ?? 0,
          cloudflare_env_ready: !!c.cloudflare_env_ready,
        }));
      }
      onStatusChange?.();
    } catch (e) {
      toast?.(e.message, "err");
    }
  };

  const saveEmbedCfg = async () => {
    setBusy((b) => ({ ...b, embedCfg: true }));
    try {
      const r = await api("/api/rag/embed/config", {
        method: "POST",
        body: JSON.stringify({
          provider: embedCfg.provider,
          api_url: embedCfg.api_url,
          model: embedCfg.model,
          cf_model: embedCfg.cf_model,
          api_key: embedCfg.api_key,
        }),
      });
      if (r.ok) {
        setEmbedCfg((prev) => ({
          ...prev,
          provider: r.provider || prev.provider,
          api_url: r.api_url ?? prev.api_url,
          model: r.model || prev.model,
          cf_model: r.cf_model || prev.cf_model,
          api_key: "",
          has_api_key: !!r.has_api_key,
          api_key_masked: r.api_key_masked || "",
          gemini_env_keys_count: r.gemini_env_keys_count ?? prev.gemini_env_keys_count,
          cloudflare_env_ready: r.cloudflare_env_ready ?? prev.cloudflare_env_ready,
        }));
        toast?.(`Anlam arama ayarı kaydedildi: ${r.provider}`);
        loadStats();
      } else {
        toast?.(r.error || "Kaydedilemedi", "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, embedCfg: false }));
    }
  };

  const testEmbedCfg = async () => {
    setBusy((b) => ({ ...b, embedTest: true }));
    try {
      const r = await api("/api/rag/embed/test", { method: "POST" });
      setEmbedTest(r);
      if (r.configured_mode === "disabled") {
        toast?.("Anlam arama kapalı (yalnızca kelime arama aktif)", "ok");
      } else if (r.configured_mode === "cloud") {
        const txt = r.custom?.ok
          ? `Özel API: ${r.custom.dim}d (${r.custom.latency_ms}ms)`
          : r.custom?.error || "Özel API HATA";
        toast?.(txt, r.ok ? "ok" : "err");
      } else if (r.configured_mode === "local") {
        const txt = r.local?.ok
          ? `Yerel Model: ${r.local.dim}d (${r.local.latency_ms}ms)`
          : r.local?.error || "Yerel Model HATA";
        toast?.(txt, r.ok ? "ok" : "err");
      } else {
        const parts = [];
        if (r.gemini) {
          parts.push(r.gemini.ok ? `Gemini ${r.gemini.dim}d (${r.gemini.latency_ms}ms)` : "Gemini HATA");
        }
        if (r.cloudflare) {
          parts.push(
            r.cloudflare.ok
              ? `Cloudflare ${r.cloudflare.dim}d (${r.cloudflare.latency_ms}ms)`
              : "Cloudflare HATA"
          );
        }
        toast?.(parts.join(" · ") || (r.ok ? "Test başarılı" : "Test başarısız"), r.ok ? "ok" : "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, embedTest: false }));
    }
  };

  const refreshStats = useEffectEvent(loadStats);
  useEffect(() => {
    refreshStats();
  }, [refreshTick]);

  const runSearch = async () => {
    if (!query.trim()) return;
    setBusy((b) => ({ ...b, search: true }));
    try {
      const r = await api("/api/rag/search", {
        method: "POST",
        body: JSON.stringify({ query: query.trim(), limit: 6 }),
      });
      setHits(r.hits || []);
      setSearchMeta({ mode: r.embedding_mode, dim: r.embedding_dim });
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, search: false }));
    }
  };

  const syncFolder = async () => {
    if (!folderPath.trim()) return toast?.("Klasör yolu gir.", "err");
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
      setLastLog(JSON.stringify(r));
      toast?.(r.ok === false ? r.error : "Klasör senkronize edildi.", r.ok === false ? "err" : "ok");
      loadStats();
    } catch (e) {
      if (e?.name !== "AbortError" && !ctrl.signal.aborted) toast?.(e.message, "err");
    } finally {
      if (ingestAbortRef.current === ctrl) setBusy((b) => ({ ...b, ingest: false }));
    }
  };

  const ingestFile = async () => {
    if (!filePath.trim()) return toast?.("Dosya yolu gir.", "err");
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
      setLastLog(JSON.stringify(r));
      toast?.(
        r.ok ? `${r.chunks_added || 0} parça eklendi (${r.embedding_mode}).` : r.error || "Hata",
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
      setLastLog(JSON.stringify(r));
      if (r.ok) setInlineText("");
      toast?.(
        r.ok ? `${r.chunks_added || 0} parça indekslendi.` : r.error || "Hata",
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
      setLastLog(JSON.stringify(r));
      if (r.ok === false) {
        toast?.(r.error || "Sohbet arşivi başarısız", "err");
      } else {
        toast?.(`${r.sessions_indexed ?? 0} sohbet bilgi deposuna arşivlendi.`, "ok");
      }
      loadStats();
    } catch (e) {
      if (e?.name !== "AbortError" && !ctrl.signal.aborted) toast?.(e.message, "err");
    } finally {
      if (archiveAbortRef.current === ctrl) setBusy((b) => ({ ...b, archive: false }));
    }
  };

  const toggleEmbedServer = async () => {
    const action = stats?.embed_server_running ? "stop" : "start";
    setBusy((b) => ({ ...b, embed: true }));
    try {
      const r = await api("/api/rag/embed/control", {
        method: "POST",
        body: JSON.stringify({ action }),
      });
      toast?.(
        r.ok === false
          ? r.error || "İşlem başarısız"
          : action === "start"
          ? "Anlam arama sunucusu başlatıldı."
          : "Anlam arama sunucusu durduruldu.",
        r.ok === false ? "err" : "ok"
      );
      await loadStats();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, embed: false }));
    }
  };

  const embedName = stats?.embed_model
    ? stats.embed_model.split(/[\\/]/).pop()
    : "Bulunamadı (Hash yedek)";

  return (
    <div className="space-y-4">
      {/* KPI Header */}
      <div className="grid grid-cols-1 @md:grid-cols-3 gap-4">
        <Panel className="p-4 flex items-center justify-between gap-3">
          <div>
            <div className="text-[10.5px] text-[var(--text-muted)]">İndekslenmiş Belge</div>
            <div className="text-lg font-mono font-semibold tabular mt-0.5">
              {stats?.stats?.documents ?? 0}
            </div>
          </div>
          <span className="w-10 h-10 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
            <Database className="w-4.5 h-4.5 text-[var(--accent-text)]" />
          </span>
        </Panel>
        <Panel className="p-4 flex items-center justify-between gap-3">
          <div>
            <div className="text-[10.5px] text-[var(--text-muted)]">Toplam Metin Parçası</div>
            <div className="text-lg font-mono font-semibold tabular mt-0.5">
              {stats?.stats?.chunks ?? 0}
            </div>
          </div>
          <span className="w-10 h-10 rounded-xl bg-[var(--info-soft)] border border-[var(--info-border)] flex items-center justify-center shrink-0">
            <FileText className="w-4.5 h-4.5 text-[var(--info-text)]" />
          </span>
        </Panel>
        <Panel className="p-4 flex items-center justify-between gap-2.5">
          <div className="min-w-0">
            <div className="flex items-center gap-1.5 text-[10.5px] text-[var(--text-muted)]">
              <StatusDot
                state={
                  stats?.embed_server_running ||
                  ["auto", "gemini", "cloudflare", "cloud"].includes(embedCfg.provider)
                    ? "on"
                    : "off"
                }
                className="w-1.5 h-1.5"
              />
              {stats?.embed_server_running
                ? `Yerel Arama Motoru (:${stats?.embed_port || 18084})`
                : ["auto", "gemini", "cloudflare", "cloud"].includes(embedCfg.provider)
                ? "Anlam Arama Motoru"
                : `Arama Sunucusu (:${stats?.embed_port || 18084})`}
            </div>
            <div className="text-[11.5px] font-mono font-medium truncate mt-1" title={stats?.embed_model || ""}>
              {stats?.embed_server_running
                ? embedName
                : ["auto", "gemini", "cloudflare", "cloud"].includes(embedCfg.provider)
                ? "Bulut Aktif (Gemini/CF · 0 MB RAM)"
                : "Kapalı (Hızlı Kelime Arama)"}
            </div>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <Button
              size="xs"
              variant={stats?.embed_server_running ? "danger" : "secondary"}
              disabled={busy.embed}
              onClick={toggleEmbedServer}
              title={stats?.embed_server_running ? "Arama sunucusunu durdur" : "Arama sunucusunu başlat"}
              className="!h-8 !rounded-xl"
            >
              {stats?.embed_server_running ? (
                <>
                  <Square className="w-3 h-3 fill-current" />
                  Durdur
                </>
              ) : (
                <>
                  <Play className="w-3 h-3 fill-current" />
                  Başlat
                </>
              )}
            </Button>
            <Button size="xs" variant="ghost" onClick={loadStats} className="!h-8 !w-8 !p-0 !rounded-xl" title="Yenile">
              <RefreshCw className="w-3.5 h-3.5" />
            </Button>
          </div>
        </Panel>
      </div>

      {/* Bulut / Yerel Embedding API Ayarları */}
      <V4RagEmbedConfigCard
        embedCfg={embedCfg}
        setEmbedCfg={setEmbedCfg}
        embedTest={embedTest}
        stats={stats}
        busy={busy}
        testEmbedCfg={testEmbedCfg}
        saveEmbedCfg={saveEmbedCfg}
      />

      {/* Main Split: Search & Ingest */}
      <div className="grid grid-cols-1 @3xl:grid-cols-12 gap-4">
        {/* Left: Hybrid Search */}
        <Panel className="@3xl:col-span-7 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
                <Search className="w-4 h-4 text-[var(--accent-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Karma Arama (Anlam + Kelime)
              </h3>
            </div>
            {searchMeta && (
              <Badge
                tone={["gemini_cloud", "cloudflare_cloud", "cloud_api", "local_gguf", "neural_gguf"].includes(searchMeta.mode) ? "success" : "neutral"}
                className="tabular shrink-0"
              >
                {searchMeta.mode} · {searchMeta.dim}d
              </Badge>
            )}
          </div>

          <div className="flex gap-2">
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !busy.search) runSearch(); }}
              placeholder="Belgeler, notlar ve geçmiş sohbetlerde ara…"
              className="flex-1 min-w-0 ui-input !h-9 !rounded-xl text-xs"
            />
            <Button
              size="sm"
              variant="primary"
              disabled={busy.search}
              onClick={runSearch}
              className="!h-9 !rounded-xl shrink-0"
            >
              <Search className="w-3.5 h-3.5" />
              {busy.search ? "Aranıyor…" : "Ara"}
            </Button>
          </div>

          <div className="space-y-2 max-h-[340px] overflow-y-auto pr-1">
            {hits.length === 0 ? (
              <div className="p-6 text-center text-[11.5px] text-[var(--text-muted)] rounded-xl border border-dashed border-[var(--border)]">
                Arama sonuçları burada skorlarıyla birlikte listelenir.
              </div>
            ) : (
              hits.map((h, i) => (
                <div
                  key={h.id ?? `${h.doc_path || h.path || "doc"}:${h.chunk_index ?? i}`}
                  className="p-3.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] space-y-1.5"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-mono text-[11px] font-semibold text-[var(--accent-text)] truncate">
                      {h.doc_path || h.path || "Belge"}
                    </span>
                    <div className="flex items-center gap-1.5 shrink-0">
                      {h.chunk_index !== undefined && (
                        <Badge tone="neutral" className="tabular">#{h.chunk_index}</Badge>
                      )}
                      <Badge tone="info" className="tabular">skor {Number(h.score || 0).toFixed(3)}</Badge>
                    </div>
                  </div>
                  <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed line-clamp-4 whitespace-pre-wrap">
                    {h.content || h.text || "(içerik boş)"}
                  </p>
                </div>
              ))
            )}
          </div>
        </Panel>

        {/* Right: Content Ingestion */}
        <V4RagIngestPanel
          ingestMode={ingestMode} setIngestMode={setIngestMode}
          folderPath={folderPath} setFolderPath={setFolderPath} syncFolder={syncFolder}
          filePath={filePath} setFilePath={setFilePath} ingestFile={ingestFile}
          inlinePath={inlinePath} setInlinePath={setInlinePath}
          inlineText={inlineText} setInlineText={setInlineText} ingestInline={ingestInline}
          archiveSessions={archiveSessions} lastLog={lastLog} busy={busy}
        />
      </div>
    </div>
  );
}
