import React, { useEffect, useEffectEvent, useState } from "react";
import { Copy, Inbox } from "lucide-react";
import { api } from "../../../api.js";
import { copyText as writeClipboard } from "../../../utils/files/clipboard.js";
import { Button } from "../../common/ui.jsx";
import VsCodeOutputBox from "../../v4/VsCodeOutputBox.jsx";
import { PillGroup, ToggleSwitch } from "../common/SettingControls.jsx";
import { EmptyState, IconButton, Row, Section, StatRow, Tabs, Tag } from "../common/StudioPrimitives.jsx";

const AGENTS = [{ value: "claude-code", label: "Claude Code" }, { value: "codex", label: "Codex" }, { value: "opencode", label: "OpenCode" }, { value: "aider", label: "Aider" }];
const ENDPOINTS = [
  ["/v1/chat/completions", "OpenAI uyumlu programlar"],
  ["/v1/responses", "Codex"],
  ["/v1/messages", "Claude uyumlu programlar"],
  ["/v1/embeddings", "Anlam araması"],
  ["/mcp", "Minus'un araçları (MCP)"],
];

/** Model bazındaki sayıları tek satıra toplar. */
function aggregateStats(raw) {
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
}

function Connect({ toast, tick }) {
  const [agent, setAgent] = useState("claude-code");
  const [lean, setLean] = useState(false);
  const [profile, setProfile] = useState(null);
  const copyText = async (text) => (await writeClipboard(text)) && toast?.("Kopyalandı.");
  const loadLaunchProfile = useEffectEvent(async (signal) => {
    try {
      const r = await api("/api/agents/launch-profile", { method: "POST", signal, body: JSON.stringify({ agent, lean }) });
      setProfile(r.profile || r);
    } catch (e) {
      if (!signal.aborted) toast?.(e.message, "err");
    }
  });
  useEffect(() => {
    const ctrl = new AbortController();
    loadLaunchProfile(ctrl.signal);
    return () => ctrl.abort();
  }, [agent, lean, tick]);
  const command = profile?.powershell_command || profile?.powershell_snippet || "";
  const origin = window.location.origin;
  return (
    <>
      <Section title="Kod yazan bir ajanı bağla" desc="Ajanı seç, komutu kopyala ve PowerShell'e yapıştır. Ajan, Minus'ta açık olan modeli kullanır.">
        <div className="flex flex-col gap-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <PillGroup label="Ajan" value={agent} onChange={setAgent} options={AGENTS} />
            <div className="flex items-center gap-3 text-[13.5px]">Az bellek kullan <ToggleSwitch label="Az bellek kullan" labelOn="" checked={lean} onChange={setLean} /></div>
          </div>
          <pre className="st-code max-h-[260px]">{command || "Komut hazırlanıyor…"}</pre>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="text-[13px] text-[var(--text-secondary)] max-w-[62ch]">{profile?.notes}</p>
            <Button size="md" variant="primary" disabled={!command} onClick={() => copyText(command)}><Copy className="w-4 h-4" /> Komutu kopyala</Button>
          </div>
        </div>
      </Section>
      <Section title="API adresleri" desc="Başka programlarda sunucu adresi istenince bunları kullan.">
        <div className="st-list">
          {ENDPOINTS.map(([path, label]) => (
            <Row key={path} title={label} meta={<span className="font-mono break-all">{origin}{path}</span>} right={<IconButton icon={Copy} label={`${label}: adresi kopyala`} onClick={() => copyText(`${origin}${path}`)} />} />
          ))}
        </div>
      </Section>
    </>
  );
}

function Requests({ toast, tick }) {
  const [monitor, setMonitor] = useState(null);
  const [stats, setStats] = useState(null);
  const [openId, setOpenId] = useState("");
  const [replay, setReplay] = useState(null);
  useEffect(() => {
    let live = true;
    Promise.all([api("/api/monitor?limit=12").catch(() => ({})), api("/api/stats?limit=10").catch(() => ({}))]).then(([m, s]) => {
      if (!live) return;
      setMonitor(m.entries || []);
      setStats(aggregateStats(s.stats || s.summary));
    });
    return () => {
      live = false;
    };
  }, [tick]);
  const inspectReplay = async (id) => {
    if (openId === id) return setOpenId("");
    setOpenId(id);
    setReplay(null);
    try {
      const r = await api(`/api/monitor/replay/${encodeURIComponent(id)}`);
      setReplay(r.ok ? { text: JSON.stringify(r.payload, null, 2) } : { bad: true, text: r.error || "Bu isteğin içeriği saklanmamış." });
    } catch (e) {
      setOpenId("");
      toast?.(e.message, "err");
    }
  };
  if (!monitor) return null;
  return (
    <>
      {stats?.total_turns > 0 && (
        <StatRow items={[
          ["Toplam yanıt", stats.total_turns.toLocaleString("tr-TR")],
          ["Önbellekten okunan", `%${Math.round(stats.avg_cache_hit_pct)}`],
          ["Ortalama yazma hızı", stats.avg_decode_tps > 0 ? `${stats.avg_decode_tps.toLocaleString("tr-TR", { maximumFractionDigits: 1 })} token/sn` : "Ölçülmedi"],
          ["Toplam token", stats.total_tokens.toLocaleString("tr-TR")],
        ]} />
      )}
      {!monitor.length ? (
        <EmptyState icon={Inbox} title="Henüz istek gelmedi" desc="Bir ajan ya da program bağlanınca gönderdikleri burada görünür." />
      ) : (
        <Section title="Son istekler">
          <div className="st-list">
            {monitor.map((e, i) => (
              <Row
                key={e.id || i}
                title={e.endpoint || e.path}
                meta={`${((e.duration_ms ?? e.latency_ms ?? 0) / 1000).toLocaleString("tr-TR", { maximumFractionDigits: 1 })} sn, ${(e.total_tokens ?? (e.prompt_tokens || 0) + (e.completion_tokens || 0)).toLocaleString("tr-TR")} token`}
                right={<><Tag tone={e.status < 400 ? "on" : "bad"}>{e.status < 400 ? "Yanıtlandı" : `Hata ${e.status}`}</Tag>{e.id && <Button size="sm" variant="secondary" aria-expanded={openId === e.id} onClick={() => inspectReplay(e.id)}>{openId === e.id ? "Kapat" : "İçeriği gör"}</Button>}</>}
              >
                {openId === e.id && replay && <div className="pt-3"><VsCodeOutputBox text={replay.text} language={replay.bad ? "terminal" : "json"} label={replay.bad ? "Hata" : "İstek içeriği"} maxHeightClass="max-h-72" /></div>}
              </Row>
            ))}
          </div>
        </Section>
      )}
    </>
  );
}

export default function GatewayPage({ place, toast, tick }) {
  const [tab, setTab] = useState(place.sub === "requests" ? "requests" : "connect");
  return (
    <>
      <Tabs value={tab} onChange={setTab} label="API ve dış ajanlar" options={[{ value: "connect", label: "Bağlan" }, { value: "requests", label: "Gelen istekler" }]} />
      {tab === "connect" ? <Connect toast={toast} tick={tick} /> : <Requests toast={toast} tick={tick} />}
    </>
  );
}
