import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import { api } from "../../api.js";
import { copyText as writeClipboard } from "../../utils/clipboard.js";
import { Button, Mark } from "../ui.jsx";
import { Empty, Facts, ListItem, Module, More, Output } from "../settings/kit.jsx";
import V4ProxyGatewayRow from "./V4ProxyGatewayRow.jsx";
import V4RemotePanel from "./V4RemotePanel.jsx";

const AGENTS = [
  { id: "claude-code", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "opencode", label: "OpenCode" },
  { id: "aider", label: "Aider" },
];

const ENDPOINTS = [
  { method: "POST", path: "/v1/chat/completions", label: "OpenAI sohbet" },
  { method: "POST", path: "/v1/responses", label: "OpenAI Responses" },
  { method: "POST", path: "/v1/messages", label: "Anthropic" },
  { method: "POST", path: "/v1/embeddings", label: "Anlam vektörü" },
  { method: "POST", path: "/mcp", label: "Minus'un araçları (MCP)" },
];

export default function V4ProxyTab({ toast, onStatusChange }) {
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

  const [busy, setBusy] = useState({});
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  const copyText = async (text, id) => {
    if (!text || !(await writeClipboard(text))) return;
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
      const [mR, sR] = await Promise.all([
        api("/api/monitor?limit=12").catch(() => ({ entries: [] })),
        api("/api/stats?limit=10").catch(() => ({ stats: {} })),
      ]);
      setMonitor(mR.entries || []);
      const agg = aggregateStats(sR.stats || sR.summary);
      if (agg) setStats(agg);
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
  }, []);

  const refreshLaunchProfile = useEffectEvent(loadLaunchProfile);
  useEffect(() => {
    refreshLaunchProfile(agent, lean);
  }, [agent, lean]);

  const origin = typeof window !== "undefined" ? window.location.origin : "";
  return (
    <>
      <V4ProxyGatewayRow endpoints={ENDPOINTS} agents={AGENTS} origin={origin} agent={agent} setAgent={setAgent} lean={lean} setLean={setLean} profile={profile} copiedId={copiedId} copyText={copyText} />

      <V4RemotePanel toast={toast} onStatusChange={onStatusChange} />

      <Module id="requests" sub={monitor.length ? `Son ${monitor.length} istek` : "Henüz istek gelmedi"} actions={<Button variant="ghost" disabled={busy.load} onClick={loadAll}>Yenile</Button>}>
        <div data-setting="monitor">
          <div className="py-3">
            <Facts items={[["Yanıt", stats.total_turns ?? 0], ["Önbellekten", `%${Math.round(stats.avg_cache_hit_pct || 0)}`], ["Ortalama hız", stats.avg_decode_tps > 0 ? `${stats.avg_decode_tps.toFixed(1)} token/sn` : "ölçülmedi"]]} />
          </div>
          {monitor.length === 0 && <Empty title="Henüz istek gelmedi" />}
          <div className="set-items">
            <More items={monitor} first={10} noun="istek" render={(e, i) => {
              const tokens = e.total_tokens ?? (e.prompt_tokens || 0) + (e.completion_tokens || 0);
              return (
                <ListItem
                  key={e.id || i}
                  mono
                  lead={<Mark state={e.status < 400 ? "on" : "bad"} label={e.status < 400 ? "Başarılı" : `Hata ${e.status}`} />}
                  title={e.endpoint || e.path}
                  active={Boolean(replayView) && replayView.id === e.id}
                  onClick={() => e.id && inspectReplay(e.id)}
                  tail={<span className="set-item-meta">{((e.duration_ms ?? e.latency_ms ?? 0) / 1000).toFixed(1)} sn, {tokens.toLocaleString("tr-TR")} token</span>}
                />
              );
            }} />
          </div>
          {replayView && (
            <div className="pt-3">
              <div className="flex items-center justify-between pb-2">
                <span className="set-note">Seçilen isteğin içeriği</span>
                <Button variant="ghost" onClick={() => setReplayView(null)}>Kapat</Button>
              </div>
              <Output className="max-h-72" text={replayView.error || (replayView.payload ? JSON.stringify(replayView.payload, null, 2) : "Bu isteğin içeriği saklanmamış.")} />
            </div>
          )}
        </div>
      </Module>
    </>
  );
}
