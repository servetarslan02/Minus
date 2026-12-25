import React, { useEffect, useRef, useState } from "react";
import {
  Terminal,
  Copy,
  Activity,
  Shield,
  Globe,
  KeyRound,
  RefreshCw,
  Check,
  Radio,
} from "lucide-react";
import { api } from "../../api.js";
import { Panel, Badge, Button, FieldLabel } from "../ui.jsx";
import V4ProxyGatewayRow from "./V4ProxyGatewayRow.jsx";

const AGENTS = [
  { id: "claude-code", label: "Claude Code", protocol: "Anthropic /v1/messages" },
  { id: "codex", label: "Codex CLI", protocol: "OpenAI /v1/responses" },
  { id: "opencode", label: "OpenCode", protocol: "OpenAI /v1/chat/completions" },
  { id: "aider", label: "Aider", protocol: "OpenAI /v1/chat/completions" },
];

const ENDPOINTS = [
  { method: "POST", path: "/v1/chat/completions", label: "OpenAI Chat" },
  { method: "POST", path: "/v1/responses", label: "Responses (Codex)" },
  { method: "POST", path: "/v1/messages", label: "Anthropic (Claude)" },
  { method: "POST", path: "/v1/embeddings", label: "Embeddings" },
  { method: "POST", path: "/mcp", label: "Minus MCP Server" },
];

export default function V4ProxyTab({ toast, refreshTick, onStatusChange }) {
  const [agent, setAgent] = useState("claude-code");
  const [lean, setLean] = useState(false);
  const [profile, setProfile] = useState(null);
  const [copiedId, setCopiedId] = useState("");

  const [monitor, setMonitor] = useState([]);
  const [replayView, setReplayView] = useState(null);
  const [stats, setStats] = useState({
    total_turns: 0,
    avg_cache_hit_pct: 0,
    avg_decode_tps: 0,
    total_tokens: 0,
    by_model: [],
  });
  const [caps, setCaps] = useState(null);

  const [remote, setRemote] = useState(null);
  const [tunnelOut, setTunnelOut] = useState("");
  const [busy, setBusy] = useState({});
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  const copyText = (text, id) => {
    if (!text) return;
    navigator.clipboard?.writeText(text)?.catch?.(() => {});
    setCopiedId(id);
    toast?.("Panoya kopyalandı.");
    clearTimeout(copyTimerRef.current);
    copyTimerRef.current = setTimeout(() => setCopiedId(""), 1500);
  };

  const aggregateStats = (raw) => {
    if (!raw) return null;
    const byModel = Array.isArray(raw.by_model) ? raw.by_model : [];
    if (byModel.length > 0) {
      let totalRuns = 0;
      let weightedCache = 0;
      let weightedTps = 0;
      let totalTokens = 0;
      for (const m of byModel) {
        const runs = Number(m.runs || 0);
        totalRuns += runs;
        weightedCache += Number(m.avg_cache_hit_pct || 0) * runs;
        weightedTps += Number(m.avg_decode_tps || 0) * runs;
        totalTokens += Number(m.total_prompt_tokens || 0) + Number(m.total_completion_tokens || 0);
      }
      return {
        total_turns: totalRuns,
        avg_cache_hit_pct: totalRuns > 0 ? weightedCache / totalRuns : 0,
        avg_decode_tps: totalRuns > 0 ? weightedTps / totalRuns : 0,
        total_tokens: totalTokens,
        by_model: byModel,
      };
    }
    return {
      total_turns: Number(raw.total_turns ?? 0),
      avg_cache_hit_pct: Number(raw.avg_cache_hit_pct ?? (raw.cache_hit_rate || 0) * 100),
      avg_decode_tps: Number(raw.avg_decode_tps ?? 0),
      total_tokens: Number(raw.total_tokens ?? 0),
      by_model: [],
    };
  };

  const loadAll = async () => {
    setBusy((b) => ({ ...b, load: true }));
    try {
      const [mR, sR, cR, rR] = await Promise.all([
        api("/api/monitor?limit=12").catch(() => ({ entries: [] })),
        api("/api/stats?limit=10").catch(() => ({ stats: {} })),
        api("/api/capabilities").catch(() => null),
        api("/api/remote/config").catch(() => null),
      ]);
      setMonitor(mR.entries || []);
      const agg = aggregateStats(sR.stats || sR.summary);
      if (agg) setStats(agg);
      if (cR) setCaps(cR);
      if (rR) {
        const cfg = rR.config || rR;
        setRemote((prev) => ({
          ...(prev || {}),
          ...cfg,
          api_key: cfg.new_api_key || cfg.api_key || prev?.api_key || "",
        }));
      }
    } finally {
      setBusy((b) => ({ ...b, load: false }));
    }
  };

  const loadLaunchProfile = async (targetAgent = agent, isLean = lean) => {
    try {
      const r = await api("/api/agents/launch-profile", {
        method: "POST",
        body: JSON.stringify({ agent: targetAgent, lean: isLean }),
      });
      setProfile(r.profile || r);
    } catch (e) {
      toast?.(e.message, "err");
    }
  };

  const inspectReplay = async (id) => {
    if (!id) return;
    try {
      const r = await api(`/api/monitor/replay/${encodeURIComponent(id)}`);
      setReplayView(r.ok ? { id, payload: r.payload } : { id, error: r.error || "Kayıt yok" });
    } catch (e) {
      toast?.(e.message, "err");
    }
  };

  useEffect(() => {
    loadAll();
  }, [refreshTick]);

  useEffect(() => {
    loadLaunchProfile(agent, lean);
  }, [agent, lean, refreshTick]);

  const updateRemote = async (patch) => {
    setBusy((b) => ({ ...b, remote: true }));
    try {
      const r = await api("/api/remote/config", {
        method: "POST",
        body: JSON.stringify({
          enabled: patch.enabled ?? remote?.enabled ?? false,
          bind_lan: patch.bind_lan ?? remote?.bind_lan ?? false,
          generate_key: !!patch.generate_key,
        }),
      });
      const cfg = r.config || r;
      setRemote((prev) => ({
        ...(prev || {}),
        ...cfg,
        api_key: cfg.new_api_key || cfg.api_key || prev?.api_key || "",
      }));
      onStatusChange?.();
      toast?.(patch.generate_key ? "Yeni API anahtarı oluşturuldu." : "Uzaktan erişim güncellendi.");
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, remote: false }));
    }
  };

  const startTunnel = async () => {
    setBusy((b) => ({ ...b, tunnel: true }));
    setTunnelOut("Cloudflare tüneli başlatılıyor…");
    try {
      const r = await api("/api/remote/tunnel/start", {
        method: "POST",
        body: JSON.stringify({}),
      });
      setTunnelOut(r.url || r.message || r.error || JSON.stringify(r));
      toast?.(r.ok ? "Tünel başlatıldı." : r.error || "Tünel başlatılamadı.", r.ok ? "ok" : "err");
    } catch (e) {
      setTunnelOut(`Hata: ${e.message}`);
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, tunnel: false }));
    }
  };

  const origin = typeof window !== "undefined" ? window.location.origin : "";

  return (
    <div className="space-y-4">
      {/* Row 1: Protocol Gateway + Agent Launcher */}
      <V4ProxyGatewayRow
        endpoints={ENDPOINTS}
        agents={AGENTS}
        origin={origin}
        caps={caps}
        agent={agent}
        setAgent={setAgent}
        lean={lean}
        setLean={setLean}
        profile={profile}
        copiedId={copiedId}
        copyText={copyText}
      />

      {/* Row 2: Live API Monitor & Remote Access */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Panel className="lg:col-span-7 p-4 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Activity className="w-4 h-4 text-[var(--info-text)]" />
              <h3 className="text-xs font-semibold">Canlı API İzleyici & Önbellek Telemetrisi</h3>
            </div>
            <Button size="xs" variant="secondary" disabled={busy.load} onClick={loadAll}>
              <RefreshCw className={`w-3 h-3 ${busy.load ? "animate-spin" : ""}`} />
              Yenile
            </Button>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
            <div className="p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10px] text-[var(--text-muted)]">Kayıtlı Tur</div>
              <div className="text-sm font-mono font-semibold mt-0.5 tabular">{stats.total_turns ?? 0}</div>
            </div>
            <div className="p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10px] text-[var(--text-muted)]">Cache Hit</div>
              <div className="text-sm font-mono font-semibold text-[var(--success-text)] mt-0.5 tabular">
                %{Math.round(stats.avg_cache_hit_pct || 0)}
              </div>
            </div>
            <div className="p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10px] text-[var(--text-muted)]">Ort. Hız</div>
              <div className="text-sm font-mono font-semibold text-[var(--info-text)] mt-0.5 tabular">
                {stats.avg_decode_tps > 0 ? `${stats.avg_decode_tps.toFixed(1)} t/s` : "—"}
              </div>
            </div>
            <div className="p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10px] text-[var(--text-muted)]">Son İstekler</div>
              <div className="text-sm font-mono font-semibold mt-0.5 tabular">{monitor.length}</div>
            </div>
          </div>

          <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-code)] overflow-hidden">
            {monitor.length === 0 ? (
              <div className="p-4 text-center text-[11px] text-[var(--text-muted)]">
                Henüz dış /v1 proxy çağrısı kaydedilmedi.
              </div>
            ) : (
              <div className="divide-y divide-[var(--border-subtle)] max-h-52 overflow-y-auto">
                {monitor.map((e, i) => {
                  const tok = e.total_tokens ?? ((e.prompt_tokens || 0) + (e.completion_tokens || 0));
                  return (
                    <div
                      key={e.id || i}
                      className="px-3 py-1.5 flex items-center justify-between gap-2 text-[11px] font-mono"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <Badge tone={e.status < 400 ? "success" : "danger"}>{e.status}</Badge>
                        <span className="truncate text-[var(--text-primary)]">{e.endpoint || e.path}</span>
                      </div>
                      <div className="flex items-center gap-2.5 text-[10px] text-[var(--text-muted)] shrink-0">
                        <span>{e.duration_ms ?? e.latency_ms ?? 0}ms</span>
                        <span>{tok} tok</span>
                        {e.id && (
                          <Button size="xs" variant="ghost" onClick={() => inspectReplay(e.id)}>
                            Yük
                          </Button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
          {replayView && (
            <div className="p-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border)] space-y-1.5">
              <div className="flex items-center justify-between text-[10.5px] font-mono">
                <span className="text-[var(--accent-text)] truncate">Replay: {replayView.id}</span>
                <Button size="xs" variant="ghost" onClick={() => setReplayView(null)}>
                  Kapat
                </Button>
              </div>
              <pre className="text-[10.5px] font-mono max-h-40 overflow-auto whitespace-pre-wrap text-[var(--text-secondary)]">
                {replayView.error
                  ? replayView.error
                  : JSON.stringify(replayView.payload, null, 2)}
              </pre>
            </div>
          )}
        </Panel>

        <Panel className="lg:col-span-5 p-4 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Shield className="w-4 h-4 text-[var(--warning-text)]" />
              <h3 className="text-xs font-semibold">Uzaktan Erişim & Tünel</h3>
            </div>
            <Badge tone={remote?.enabled ? "success" : "neutral"}>
              {remote?.enabled ? "Bearer Korumalı" : "Sadece Yerel"}
            </Badge>
          </div>

          <div className="space-y-2.5">
            <div className="flex items-center justify-between p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div>
                <div className="text-[11.5px] font-medium">API Anahtarı Doğrulaması</div>
                <div className="text-[10px] text-[var(--text-muted)]">
                  Dış erişimde Bearer token zorunluluğu
                </div>
              </div>
              <Button
                size="xs"
                variant={remote?.enabled ? "danger" : "primary"}
                disabled={busy.remote}
                onClick={() => updateRemote({ enabled: !remote?.enabled })}
              >
                {remote?.enabled ? "Kapat" : "Aktifleştir"}
              </Button>
            </div>

            <div className="flex items-center justify-between p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div>
                <div className="text-[11.5px] font-medium">Yerel Ağ (LAN) Dinleme</div>
                <div className="text-[10px] text-[var(--text-muted)]">
                  {remote?.bind_lan ? "0.0.0.0 açık" : "127.0.0.1 yerel"}
                </div>
              </div>
              <Button
                size="xs"
                variant="secondary"
                disabled={busy.remote}
                onClick={() => updateRemote({ bind_lan: !remote?.bind_lan })}
              >
                {remote?.bind_lan ? "Yerel Yap" : "LAN Aç"}
              </Button>
            </div>

            <div className="space-y-1.5">
              <FieldLabel right={remote?.key_count ? `${remote.key_count} kayıtlı` : undefined}>
                Bearer API Anahtarı
              </FieldLabel>
              <div className="flex items-center gap-1.5">
                <input
                  readOnly
                  value={
                    remote?.api_key ||
                    (remote?.key_count > 0
                      ? `${remote.key_count} anahtar aktif (yenisi için Üret)`
                      : "Henüz anahtar oluşturulmadı")
                  }
                  className="flex-1 ui-input font-mono text-[11px]"
                />
                <Button
                  size="xs"
                  variant="secondary"
                  disabled={!remote?.api_key}
                  onClick={() => copyText(remote?.api_key || "", "api_key")}
                >
                  {copiedId === "api_key" ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                </Button>
                <Button
                  size="xs"
                  variant="accentSoft"
                  disabled={busy.remote}
                  onClick={() => updateRemote({ generate_key: true })}
                >
                  <KeyRound className="w-3 h-3" />
                  Üret
                </Button>
              </div>
            </div>

            <div className="pt-1 border-t border-[var(--border-subtle)] space-y-2">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-medium flex items-center gap-1.5">
                  <Globe className="w-3.5 h-3.5 text-[var(--info-text)]" />
                  Cloudflare Quick Tunnel
                </span>
                <Button size="xs" variant="secondary" disabled={busy.tunnel} onClick={startTunnel}>
                  {busy.tunnel ? "Başlatılıyor…" : "Tünel Başlat"}
                </Button>
              </div>
              {tunnelOut && (
                <div className="p-2.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)] space-y-1.5">
                  <div className="font-mono text-[10.5px] break-all">{tunnelOut}</div>
                  {tunnelOut.includes("cloudflared") && tunnelOut.includes("bulunamadı") && (
                    <div className="flex items-center justify-between gap-2 pt-1 border-t border-[var(--border-subtle)] text-[10px] text-[var(--text-muted)]">
                      <span>Kurulum: <code className="text-[var(--accent-text)]">winget install Cloudflare.cloudflared</code></span>
                      <button
                        type="button"
                        onClick={() => copyText("winget install Cloudflare.cloudflared", "cf_install")}
                        className="text-[var(--accent-text)] hover:underline cursor-pointer shrink-0"
                      >
                        Kopyala
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        </Panel>
      </div>
    </div>
  );
}
