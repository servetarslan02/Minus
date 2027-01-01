import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import VsCodeOutputBox from "./VsCodeOutputBox.jsx";
import { Activity, RefreshCw } from "lucide-react";
import { api } from "../../api.js";
import { Panel, Badge, Button } from "../ui.jsx";
import V4ProxyGatewayRow from "./V4ProxyGatewayRow.jsx";
import V4RemotePanel from "./V4RemotePanel.jsx";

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
      const [mR, sR, cR] = await Promise.all([
        api("/api/monitor?limit=12").catch(() => ({ entries: [] })),
        api("/api/stats?limit=10").catch(() => ({ stats: {} })),
        api("/api/capabilities").catch(() => null),
      ]);
      setMonitor(mR.entries || []);
      const agg = aggregateStats(sR.stats || sR.summary);
      if (agg) setStats(agg);
      if (cR) setCaps(cR);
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

  const refreshLaunchProfile = useEffectEvent(loadLaunchProfile);
  useEffect(() => {
    refreshLaunchProfile(agent, lean);
  }, [agent, lean, refreshTick]);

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
      <div className="grid grid-cols-1 @3xl:grid-cols-12 gap-4">
        <Panel className="@3xl:col-span-7 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--info-soft)] border border-[var(--info-border)] flex items-center justify-center shrink-0">
                <Activity className="w-4 h-4 text-[var(--info-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Canlı Bağlantı İzleyici ve Önbellek
              </h3>
            </div>
            <Button
              size="xs"
              variant="secondary"
              disabled={busy.load}
              onClick={loadAll}
              className="!h-8 !rounded-xl shrink-0"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${busy.load ? "animate-spin" : ""}`} />
              Yenile
            </Button>
          </div>

          <div className="grid grid-cols-2 @md:grid-cols-4 gap-2.5">
            <div className="p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10.5px] text-[var(--text-muted)]">Kayıtlı Tur</div>
              <div className="text-sm font-mono font-semibold mt-0.5 tabular">{stats.total_turns ?? 0}</div>
            </div>
            <div className="p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10.5px] text-[var(--text-muted)]">Önbellekten</div>
              <div className="text-sm font-mono font-semibold text-[var(--success-text)] mt-0.5 tabular">
                %{Math.round(stats.avg_cache_hit_pct || 0)}
              </div>
            </div>
            <div className="p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10.5px] text-[var(--text-muted)]">Ort. Hız</div>
              <div className="text-sm font-mono font-semibold text-[var(--info-text)] mt-0.5 tabular">
                {stats.avg_decode_tps > 0 ? `${stats.avg_decode_tps.toFixed(1)} t/s` : "—"}
              </div>
            </div>
            <div className="p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
              <div className="text-[10.5px] text-[var(--text-muted)]">Son İstekler</div>
              <div className="text-sm font-mono font-semibold mt-0.5 tabular">{monitor.length}</div>
            </div>
          </div>

          <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-code)] overflow-hidden">
            {monitor.length === 0 ? (
              <div className="p-4 text-center text-[11px] text-[var(--text-muted)]">
                Henüz dış programlardan gelen istek kaydedilmedi.
              </div>
            ) : (
              <div className="divide-y divide-[var(--border-subtle)] max-h-52 overflow-y-auto">
                {monitor.map((e, i) => {
                  const tok = e.total_tokens ?? ((e.prompt_tokens || 0) + (e.completion_tokens || 0));
                  return (
                    <div
                      key={e.id || i}
                      className="px-3 py-2 flex items-center justify-between gap-2 text-[11px] font-mono"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <Badge tone={e.status < 400 ? "success" : "danger"} className="tabular">{e.status}</Badge>
                        <span className="truncate text-[var(--text-primary)]">{e.endpoint || e.path}</span>
                      </div>
                      <div className="flex items-center gap-2.5 text-[10.5px] tabular text-[var(--text-muted)] shrink-0">
                        <span>{e.duration_ms ?? e.latency_ms ?? 0}ms</span>
                        <span>{tok} tok</span>
                        {e.id && (
                          <Button size="xs" variant="ghost" onClick={() => inspectReplay(e.id)} className="!h-7 !rounded-lg">
                            İncele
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
            <div className="p-3 rounded-xl bg-[var(--bg-code)] border border-[var(--border)] space-y-2">
              <div className="flex items-center justify-between text-[10.5px] font-mono">
                <span className="text-[var(--accent-text)] truncate">Kayıt: {replayView.id}</span>
                <Button size="xs" variant="ghost" onClick={() => setReplayView(null)} className="!h-7 !rounded-lg">
                  Kapat
                </Button>
              </div>
              <VsCodeOutputBox
                text={replayView.error ? replayView.error : JSON.stringify(replayView.payload, null, 2)}
                language={replayView.error ? "terminal" : "json"}
                label={replayView.error ? "Hata" : "İstek İçeriği"}
                maxHeightClass="max-h-48"
              />
            </div>
          )}
        </Panel>

        <V4RemotePanel toast={toast} refreshTick={refreshTick} onStatusChange={onStatusChange} />
      </div>
    </div>
  );
}
