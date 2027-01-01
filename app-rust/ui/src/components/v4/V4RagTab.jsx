import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import { api } from "../../api.js";
import { Button, Mark } from "../ui.jsx";
import { Empty, Facts, Module, Row } from "../settings/kit.jsx";
import V4RagEmbedConfigCard from "./V4RagEmbedConfigCard.jsx";
import V4RagIngestPanel from "./V4RagIngestPanel.jsx";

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

export default function V4RagTab({ toast, onStatusChange }) {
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
  const [lastLog, setLastLog] = useState(null);
  const [savedEmbed, setSavedEmbed] = useState(null);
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
        setSavedEmbed({ provider: c.provider || "auto", api_url: c.api_url || embedCfg.api_url, model: c.model || embedCfg.model, cf_model: c.cf_model || embedCfg.cf_model });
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
  }, []);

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
      setLastLog({ ok: r.ok, text: ingestText(r) });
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
      setLastLog({ ok: r.ok, text: ingestText(r) });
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
      setLastLog({ ok: r.ok, text: ingestText(r) });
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
      setLastLog({ ok: r.ok, text: ingestText(r) });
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

  const gemini = stats?.gemini_env_keys_count > 0;
  const cloud = { auto: gemini || stats?.cloudflare_env_ready, gemini, cloudflare: stats?.cloudflare_env_ready, cloud: stats?.embed_has_key }[savedEmbed?.provider];
  const changed = Boolean(savedEmbed) && (Boolean(embedCfg.api_key) || ["provider", "api_url", "model", "cf_model"].some((k) => embedCfg[k] !== savedEmbed[k]));
  return (
    <>
      <Module id="docs" sub={`${stats?.stats?.documents ?? 0} belge, arama ${stats?.embed_server_running ? "bu bilgisayarda" : cloud ? "bulutta" : "yalnız kelimeyle"}`} actions={<Button variant="ghost" onClick={loadStats}>Yenile</Button>}>
        <Facts items={[["Belge", stats?.stats?.documents ?? 0], ["Parça", stats?.stats?.chunks ?? 0], ["Arama", stats?.embed_server_running ? "bu bilgisayarda" : cloud ? "bulutta" : "yalnız kelimeyle"]]} />
        <form className="flex gap-2 py-3" data-setting="rag-search" onSubmit={(e) => { e.preventDefault(); if (!busy.search) runSearch(); }}>
          <input value={query} aria-label="Aranacak" onChange={(e) => setQuery(e.target.value)} placeholder="Ne arıyorsun?" className="ui-input !h-[34px] min-w-0 flex-1" />
          <Button type="submit" className="!h-[34px]" disabled={busy.search || !query.trim()}>{busy.search ? "Aranıyor" : "Ara"}</Button>
        </form>
        {searchMeta && hits.length === 0 && <Empty title="Sonuç yok" desc="Başka kelimelerle dene ya da belge ekle." />}
        {hits.map((h, i) => (
          <div key={h.id ?? `${h.doc_path || h.path || "doc"}:${h.chunk_index ?? i}`} className="border-t border-[var(--border-subtle)] py-3">
            <div className="flex items-baseline gap-3">
              <span className="min-w-0 flex-1 truncate font-medium" title={h.doc_path || h.path}>{String(h.doc_path || h.path || "Belge").split(/[\\/]/).pop()}</span>
              <span className="set-item-meta">puan {Number(h.score || 0).toFixed(3)}</span>
            </div>
            <p className="mt-1 max-w-[80ch] whitespace-pre-wrap break-words text-[12.5px] leading-5 text-[var(--text-secondary)] line-clamp-4">{h.content || h.text || "Metin yok"}</p>
          </div>
        ))}
      </Module>
      <V4RagIngestPanel
        ingestMode={ingestMode} setIngestMode={setIngestMode}
        folderPath={folderPath} setFolderPath={setFolderPath} syncFolder={syncFolder}
        filePath={filePath} setFilePath={setFilePath} ingestFile={ingestFile}
        inlinePath={inlinePath} setInlinePath={setInlinePath}
        inlineText={inlineText} setInlineText={setInlineText} ingestInline={ingestInline}
        archiveSessions={archiveSessions} lastLog={lastLog} busy={busy} toast={toast}
      />
      <V4RagEmbedConfigCard embedCfg={embedCfg} setEmbedCfg={setEmbedCfg} embedTest={embedTest} busy={busy} testEmbedCfg={testEmbedCfg} saveEmbedCfg={saveEmbedCfg} changed={changed} source={stats?.embed_server_running ? "Bu bilgisayarda" : cloud ? "Bulutta" : "Kapalı, yalnız kelimeyle aranır"}>
        <Row id="embed-server" title={stats?.embed_model ? `Yerel sunucu: ${stats.embed_model.split(/[\\/]/).pop()}` : "Yerel sunucu: model bulunamadı"} desc={stats?.embed_server_running ? `Çalışıyor, port ${stats.embed_port || 18084}` : "Kaynak \"Bu bilgisayarda\" seçiliyken gerekir."}>
          <Mark state={stats?.embed_server_running ? "on" : "off"} />
          <Button variant={stats?.embed_server_running ? "danger" : "secondary"} disabled={busy.embed || (!stats?.embed_server_running && !stats?.embed_model)} onClick={toggleEmbedServer}>{stats?.embed_server_running ? "Durdur" : "Başlat"}</Button>
        </Row>
      </V4RagEmbedConfigCard>
    </>
  );
}
