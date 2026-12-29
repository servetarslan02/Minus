import React, { useEffect, useRef, useState } from "react";
import {
  Globe,
  Search,
  Play,
  ExternalLink,
  RefreshCw,
  SquarePlay,
  Copy,
  Check,
  Clock,
} from "lucide-react";
import { api } from "../../api.js";
import { Panel, Badge, Button, FieldLabel } from "../ui.jsx";

export default function V4ResearchTab({ toast, refreshTick }) {
  const [query, setQuery] = useState("");
  const [urlsText, setUrlsText] = useState("");
  const [researchOut, setResearchOut] = useState(null);
  const [runs, setRuns] = useState([]);

  const [cdpPort, setCdpPort] = useState("9222");
  const [cdpStatus, setCdpStatus] = useState("");
  const [tabs, setTabs] = useState([]);
  const [openUrl, setOpenUrl] = useState("https://example.com");

  const [ytUrl, setYtUrl] = useState("");
  const [ytOut, setYtOut] = useState("");
  const [copiedYt, setCopiedYt] = useState(false);
  const copyTimerRef = useRef(null);
  const cdpTimerRef = useRef(null);

  const [busy, setBusy] = useState({});
  useEffect(() => () => { clearTimeout(copyTimerRef.current); clearTimeout(cdpTimerRef.current); }, []);

  const loadRuns = async () => {
    try {
      const r = await api("/api/research/runs");
      setRuns(r.runs || []);
    } catch {
      /* noop */
    }
  };

  const loadTabs = async (silent = false) => {
    setBusy((b) => ({ ...b, tabs: true }));
    try {
      const port = Math.min(65535, Math.max(1, Math.floor(Number(cdpPort) || 9222)));
      const r = await api(`/api/browser/cdp/tabs?port=${port}`);
      if (r.ok) {
        setTabs(Array.isArray(r.tabs) ? r.tabs : []);
        setCdpStatus(`Bağlı (:${port} · ${(r.tabs || []).length} sekme)`);
      } else {
        setTabs([]);
        setCdpStatus(r.error || "CDP kapalı");
        if (!silent) toast?.(r.error || "CDP tarayıcı açık değil.", "err");
      }
    } catch (e) {
      if (!silent) toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, tabs: false }));
    }
  };

  useEffect(() => {
    loadRuns();
    loadTabs(true);
  }, [refreshTick]);

  const runResearch = async () => {
    if (!query.trim()) return toast?.("Araştırma sorgusu gerekli.", "err");
    setBusy((b) => ({ ...b, research: true }));
    try {
      const urls = urlsText
        .split(/\r?\n/)
        .map((s) => s.trim())
        .filter(Boolean);
      const r = await api("/api/research/run", {
        method: "POST",
        body: JSON.stringify({ query: query.trim(), urls }),
      });
      setResearchOut(r);
      toast?.(r.ok === false ? r.error || "Hata" : "Derin araştırma tamamlandı.", r.ok === false ? "err" : "ok");
      loadRuns();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, research: false }));
    }
  };

  const startCdp = async () => {
    setBusy((b) => ({ ...b, cdpStart: true }));
    try {
      const r = await api("/api/browser/cdp/start", {
        method: "POST",
        body: JSON.stringify({ cdp_port: Math.min(65535, Math.max(1, Math.floor(Number(cdpPort) || 9222))) }),
      });
      setCdpStatus(r.ok ? (r.fallback_used ? "Başlatıldı (yedek tarayıcı)" : "Başlatıldı") : r.error || "Başlatılamadı");
      toast?.(r.ok ? "CDP tarayıcı başlatıldı ve hazır." : r.error || "Başlatılamadı.", r.ok ? "ok" : "err");
      clearTimeout(cdpTimerRef.current);
      if (r.ok) {
        loadTabs(true);
      } else {
        cdpTimerRef.current = setTimeout(() => loadTabs(true), 1500);
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, cdpStart: false }));
    }
  };

  const openCdpTab = async () => {
    if (!openUrl.trim()) return;
    setBusy((b) => ({ ...b, cdpOpen: true }));
    try {
      const r = await api("/api/browser/cdp/open", {
        method: "POST",
        body: JSON.stringify({ url: openUrl.trim(), cdp_port: Math.min(65535, Math.max(1, Math.floor(Number(cdpPort) || 9222))) }),
      });
      toast?.(r.ok ? "Sekme açıldı." : r.error || "Sekme açılamadı.", r.ok ? "ok" : "err");
      if (r.ok) loadTabs(true);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, cdpOpen: false }));
    }
  };

  const fetchYt = async () => {
    if (!ytUrl.trim()) return toast?.("YouTube URL gir.", "err");
    setBusy((b) => ({ ...b, yt: true }));
    setYtOut("Transkript çekiliyor…");
    try {
      const r = await api("/api/youtube/transcript", {
        method: "POST",
        body: JSON.stringify({ url: ytUrl.trim() }),
      });
      if (r.ok === false) {
        setYtOut(`Hata: ${r.error || "Alınamadı"}`);
        toast?.(r.error || "Transkript alınamadı.", "err");
      } else {
        setYtOut(r.transcript || r.text || JSON.stringify(r, null, 2));
        toast?.("Transkript alındı.");
      }
    } catch (e) {
      setYtOut(`Hata: ${e.message}`);
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, yt: false }));
    }
  };

  return (
    <div className="space-y-4">
      {/* Row 1: Deep Research + Past Runs */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Panel className="lg:col-span-7 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
                <Search className="w-4 h-4 text-[var(--accent-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Derin Web Araştırması
              </h3>
            </div>
            <Badge tone="accent" className="shrink-0">Güvenlik Korumalı</Badge>
          </div>
          <div className="space-y-2.5">
            <FieldLabel>Araştırma Konusu / Sorgu</FieldLabel>
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Ör: Rust Axum SSE streaming en iyi pratikler"
              className="w-full ui-input !h-9 !rounded-xl text-xs"
            />
            <FieldLabel>Kaynak URL'ler (isteğe bağlı, her satıra bir URL)</FieldLabel>
            <textarea
              rows={2}
              value={urlsText}
              onChange={(e) => setUrlsText(e.target.value)}
              placeholder="https://docs.rs/axum/latest/axum/"
              className="w-full ui-input !rounded-xl font-mono text-[11px] resize-y"
            />
            <div className="flex justify-end">
              <Button
                size="sm"
                variant="primary"
                disabled={busy.research}
                onClick={runResearch}
                className="!h-9 !rounded-xl"
              >
                <Play className="w-3 h-3 fill-current" />
                {busy.research ? "Araştırılıyor…" : "Araştırmayı Başlat"}
              </Button>
            </div>
          </div>
          {researchOut && (
            <div className="p-3.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] space-y-2">
              {typeof researchOut === "object" && Array.isArray(researchOut.citations) && researchOut.citations.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5 pb-2 border-b border-[var(--border-subtle)]">
                  {researchOut.citations.map((c, idx) => (
                    <Badge key={idx} tone={c.ok ? "info" : "danger"} className="tabular">
                      [{c.index ?? idx + 1}] {c.ok ? `${c.chars ?? 0} kar.` : "hata"}
                    </Badge>
                  ))}
                </div>
              )}
              <pre className="font-sans text-[11.5px] leading-relaxed max-h-52 overflow-y-auto whitespace-pre-wrap text-[var(--text-primary)]">
                {typeof researchOut === "string"
                  ? researchOut
                  : researchOut.report_md || researchOut.report || researchOut.summary || JSON.stringify(researchOut, null, 2)}
              </pre>
            </div>
          )}
        </Panel>

        <Panel className="lg:col-span-5 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                <Clock className="w-4 h-4 text-[var(--text-secondary)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate tabular">
                Geçmiş Araştırmalar ({runs.length})
              </h3>
            </div>
            <Button
              size="xs"
              variant="ghost"
              onClick={loadRuns}
              className="!h-8 !w-8 !p-0 !rounded-xl shrink-0"
              title="Yenile"
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </Button>
          </div>
          <div className="space-y-2 max-h-[260px] overflow-y-auto pr-1">
            {runs.length === 0 ? (
              <div className="p-5 text-center text-[11px] text-[var(--text-muted)] rounded-xl border border-dashed border-[var(--border)]">
                Henüz kayıtlı derin araştırma koşusu yok.
              </div>
            ) : (
              runs.map((run, idx) => {
                const citCount = Array.isArray(run.citations) ? run.citations.length : run.sources_count ?? 0;
                return (
                  <button
                    key={run.id || idx}
                    type="button"
                    onClick={() => setResearchOut(run)}
                    className="w-full text-left px-3 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] hover:border-[var(--accent-border)] transition cursor-pointer"
                  >
                    <div className="text-[11.5px] font-medium truncate">{run.query || run.title || `Koşu #${idx + 1}`}</div>
                    <div className="text-[10px] font-mono tabular text-[var(--text-muted)] mt-0.5 flex items-center justify-between">
                      <span>{run.status || "tamamlandı"}</span>
                      <span>{citCount} kaynak</span>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </Panel>
      </div>

      {/* Row 2: CDP Browser Control + YouTube Transcript */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Panel className="lg:col-span-7 p-4 space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--info-soft)] border border-[var(--info-border)] flex items-center justify-center shrink-0">
                <Globe className="w-4 h-4 text-[var(--info-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Tarayıcı Otomasyonu (CDP)
              </h3>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              <input
                value={cdpPort}
                onChange={(e) => setCdpPort(e.target.value)}
                className="w-16 ui-input !h-8 !py-0 !rounded-xl font-mono text-[11px] text-center tabular"
                title="Tarayıcı bağlantı portu"
              />
              <Button
                size="xs"
                variant="primary"
                disabled={busy.cdpStart}
                onClick={startCdp}
                className="!h-8 !rounded-xl"
              >
                <Play className="w-3 h-3 fill-current" />
                Başlat
              </Button>
              <Button
                size="xs"
                variant="secondary"
                disabled={busy.tabs}
                onClick={() => loadTabs(false)}
                className="!h-8 !rounded-xl"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${busy.tabs ? "animate-spin" : ""}`} />
                Sekmeler
              </Button>
            </div>
          </div>

          <div className="flex gap-2">
            <input
              value={openUrl}
              onChange={(e) => setOpenUrl(e.target.value)}
              placeholder="https://..."
              className="flex-1 min-w-0 ui-input !h-9 !rounded-xl font-mono text-xs"
            />
            <Button
              size="sm"
              variant="secondary"
              disabled={busy.cdpOpen}
              onClick={openCdpTab}
              className="!h-9 !rounded-xl shrink-0"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              Sekme Aç
            </Button>
          </div>

          <div className="rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] p-3 space-y-1.5 max-h-40 overflow-y-auto">
            {tabs.length === 0 ? (
              <div className="text-[11px] text-[var(--text-muted)] text-center py-2">
                {cdpStatus || "Açık CDP sekmesi bulunamadı."}
              </div>
            ) : (
              tabs.map((t, i) => (
                <div
                  key={t.id || i}
                  className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-[var(--bg-surface)] text-[11px]"
                >
                  <span className="font-medium truncate">{t.title || "Sekme"}</span>
                  <span className="font-mono text-[10px] text-[var(--text-muted)] truncate max-w-[220px]">
                    {t.url}
                  </span>
                </div>
              ))
            )}
          </div>
        </Panel>

        <Panel className="lg:col-span-5 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--danger-soft)] border border-[var(--danger-border)] flex items-center justify-center shrink-0">
                <SquarePlay className="w-4 h-4 text-[var(--danger-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                YouTube Transkript
              </h3>
            </div>
            {ytOut && (
              <Button
                size="xs"
                variant="ghost"
                onClick={() => {
                  navigator.clipboard?.writeText(ytOut)?.catch?.(() => {});
                  setCopiedYt(true);
                  toast?.("Transkript kopyalandı.");
                  clearTimeout(copyTimerRef.current);
                  copyTimerRef.current = setTimeout(() => setCopiedYt(false), 1500);
                }}
                className="!h-8 !rounded-xl shrink-0"
              >
                {copiedYt ? <Check className="w-3.5 h-3.5 text-[var(--success-text)]" /> : <Copy className="w-3.5 h-3.5" />}
                Kopyala
              </Button>
            )}
          </div>
          <div className="flex gap-2">
            <input
              value={ytUrl}
              onChange={(e) => setYtUrl(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !busy.yt) fetchYt(); }}
              placeholder="https://www.youtube.com/watch?v=..."
              className="flex-1 min-w-0 ui-input !h-9 !rounded-xl font-mono text-xs"
            />
            <Button
              size="sm"
              variant="primary"
              disabled={busy.yt}
              onClick={fetchYt}
              className="!h-9 !rounded-xl shrink-0"
            >
              {busy.yt ? "…" : "Çek"}
            </Button>
          </div>
          <pre
            className={`p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] font-mono text-[10.5px] min-h-[110px] max-h-40 overflow-y-auto whitespace-pre-wrap ${
              ytOut ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]"
            }`}
          >
            {ytOut || "Video bağlantısı girildiğinde altyazı/transkript burada görünür."}
          </pre>
        </Panel>
      </div>
    </div>
  );
}
