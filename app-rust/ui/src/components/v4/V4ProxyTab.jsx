import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import { Eye, EyeOff } from "lucide-react";
import { api } from "../../api.js";
import { copyText as writeClipboard } from "../../utils/clipboard.js";
import { Button, Mark } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { More, CopyButton, Empty, Facts, ListItem, Module, Notice, Output, Row, Switch } from "../settings/kit.jsx";
import V4ProxyGatewayRow from "./V4ProxyGatewayRow.jsx";

const INSTALL = "winget install Cloudflare.cloudflared";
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
  const [showApiKey, setShowApiKey] = useState(false);

  const [monitor, setMonitor] = useState([]);
  const [replayView, setReplayView] = useState(null);
  const [stats, setStats] = useState({
    total_turns: 0,
    avg_cache_hit_pct: 0,
    avg_decode_tps: 0,
    total_tokens: 0,
    by_model: [],
  });

  const [remote, setRemote] = useState(null);
  const [tunnelError, setTunnelError] = useState("");
  // `null`: bu sunucu tüneli kapatamıyor ya da durumunu söyleyemiyor; o zaman açılmasına da izin verilmez.
  const [tunnel, setTunnel] = useState(null);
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
      const [mR, sR, rR] = await Promise.all([
        api("/api/monitor?limit=12").catch(() => ({ entries: [] })),
        api("/api/stats?limit=10").catch(() => ({ stats: {} })),
        api("/api/remote/config").catch(() => null),
      ]);
      setMonitor(mR.entries || []);
      const agg = aggregateStats(sR.stats || sR.summary);
      if (agg) setStats(agg);
      if (rR) {
        const cfg = rR.config || rR;
        setRemote((prev) => ({
          ...prev,
          ...cfg,
          api_key: cfg.new_api_key || cfg.api_key || prev?.api_key || "",
        }));
      }
    } finally {
      setBusy((b) => ({ ...b, load: false }));
    }
  };

  const loadTunnel = async () => {
    const r = await api("/api/remote/tunnel").catch(() => null);
    setTunnel(typeof r?.running === "boolean" ? r : null);
  };
  const readTunnel = useEffectEvent(loadTunnel);
  useEffect(() => {
    readTunnel();
  }, []);
  // Açık tünel izlenir: adresi sonradan gelebilir, cloudflared kendiliğinden kapanabilir.
  useEffect(() => {
    if (!tunnel?.running) return undefined;
    const t = setInterval(() => !document.hidden && readTunnel(), tunnel.url ? 15000 : 2500);
    return () => clearInterval(t);
  }, [tunnel?.running, tunnel?.url]);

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

  const updateRemote = async (patch) => {
    setBusy((b) => ({ ...b, remote: true }));
    const bindLan = patch.bind_lan ?? remote?.bind_lan ?? false;
    try {
      const r = await api("/api/remote/config", {
        method: "POST",
        body: JSON.stringify({
          // Yerel ağ açıkken anahtar hep sorulur; anahtarsız açık ağ hiçbir düğmeden çıkmaz.
          enabled: bindLan || (patch.enabled ?? remote?.enabled ?? false),
          bind_lan: bindLan,
          generate_key: !!patch.generate_key,
          ...(patch.disable_tools_remote === undefined ? {} : { disable_tools_remote: patch.disable_tools_remote }),
        }),
      });
      const cfg = r.config || r;
      setRemote((prev) => ({
        ...prev,
        ...cfg,
        api_key: cfg.new_api_key || cfg.api_key || prev?.api_key || "",
      }));
      onStatusChange?.();
      if (!cfg.ok && cfg.error) throw new Error(cfg.error);
      toast?.(patch.generate_key ? "Yeni erişim anahtarı hazır." : "Uzaktan erişim güncellendi.");
      return true;
    } catch (e) {
      toast?.(e.message, "err");
      return false;
    } finally {
      setBusy((b) => ({ ...b, remote: false }));
    }
  };

  // Eski sunucu, anahtar sorma açılınca bu bilgisayarın kendi ekranını da dışarıda bırakır ve sahte yerel isteği
  // ayırt edemez. Anahtarları adıyla listeleyen sunucu ikisini de düzeltmiştir; erişim yalnız onda açılabilir.
  const safe = Array.isArray(remote?.keys);
  const withKey = { enabled: true, generate_key: !remote?.key_count };
  const openTunnel = async () => {
    const sure = await confirmAction({ title: "İnternete aç", description: "Cloudflare geçici bir adres açar; adresi bilen herkes giriş ekranına ulaşır ama erişim anahtarı olmadan giremez. Anahtar sorma kapalıysa açılır, anahtar yoksa üretilir. Adres sen kapatınca ya da Minus kapanınca kapanır.", confirmText: "Adres aç", tone: "danger" });
    if (!sure) return;
    setTunnelError("");
    // Anahtar hazır olmadan internete çıkılmaz.
    if ((!remote?.enabled || !remote.key_count) && !(await updateRemote(withKey))) return;
    setBusy((b) => ({ ...b, tunnel: true }));
    try {
      const r = await api("/api/remote/tunnel/start", { method: "POST", timeoutMs: 40000, body: "{}" });
      if (!r?.ok) setTunnelError(r?.error || "Adres açılamadı.");
    } catch (e) {
      setTunnelError(e.message);
    } finally {
      await loadTunnel();
      setBusy((b) => ({ ...b, tunnel: false }));
    }
  };
  const closeTunnel = async () => {
    setBusy((b) => ({ ...b, tunnel: true }));
    try {
      const r = await api("/api/remote/tunnel/stop", { method: "POST", body: "{}" });
      if (!r?.ok) throw new Error(r?.error || "");
      toast?.("İnternet adresi kapandı.");
      return true;
    } catch (e) {
      toast?.(`İnternet adresi kapatılamadı. Minus'u kapatırsan o da kapanır. ${e.message}`, "err");
      return false;
    } finally {
      await loadTunnel();
      setBusy((b) => ({ ...b, tunnel: false }));
    }
  };
  const stopAskingKey = async () => {
    const open = [remote.bind_lan && "yerel ağ", tunnel?.running && "internet adresi"].filter(Boolean);
    const sure = !open.length || (await confirmAction({ title: "Dışarıdan erişim kapanacak", description: `Anahtar sorulmadan dışarıdan erişim açık kalamaz. Anahtar sormayı kapatırsan ${open.join(" ve ")} da kapanır, öteki cihazlar bağlanamaz.`, confirmText: "Hepsini kapat" }));
    // İnternet adresi kapanmadan anahtar sorma kapatılmaz.
    if (!sure || (tunnel?.running && !(await closeTunnel()))) return;
    updateRemote({ enabled: false, bind_lan: false, disable_tools_remote: true });
  };

  const cloudflaredMissing = /cloudflared/.test(tunnelError) && /bulunamadı/.test(tunnelError);
  const origin = typeof window !== "undefined" ? window.location.origin : "";
  const lanText = remote?.restart_required ? "Minus yeniden başlayınca geçerli olur." : remote?.bind_lan ? "Aynı ağdaki cihazlar bağlanabilir." : "Şu an yalnız bu bilgisayar bağlanabiliyor.";
  return (
    <>
      <V4ProxyGatewayRow endpoints={ENDPOINTS} agents={AGENTS} origin={origin} agent={agent} setAgent={setAgent} lean={lean} setLean={setLean} profile={profile} copiedId={copiedId} copyText={copyText} />

      <Module id="remote" sub={!remote ? "Okunuyor" : [remote.bind_lan ? "Yerel ağa açık" : "Yalnız bu bilgisayar", remote.enabled ? "anahtar soruluyor" : "anahtar sorulmuyor", tunnel?.running && "internete açık", remote.disable_tools_remote === false && "yazma izni açık"].filter(Boolean).join(", ")}>
        {remote && !safe && <Notice>Uzaktan erişim bu sürümde açılamıyor: giriş denetimi henüz yeterince güvenli değil. Güvenli sürüm gelince buradan açılacak.</Notice>}
        {remote?.bind_lan && !remote.enabled && (
          <Notice tone="warn" action={safe ? <Button variant="primary" disabled={busy.remote} onClick={() => updateRemote(withKey)}>Anahtar sor</Button> : <Button variant="primary" disabled={busy.remote} onClick={() => updateRemote({ bind_lan: false })}>Yerel ağı kapat</Button>}>Yerel ağ şu an anahtarsız açık. Aynı ağdaki biri bu bilgisayara ulaşabilir.</Notice>
        )}
        <Row id="remote-key" title="Dışarıdan gelene anahtar sor" desc="Bu bilgisayar dışından bağlananlar erişim anahtarını yazmalı.">
          <Switch label="Dışarıdan gelene anahtar sor" checked={remote?.enabled} disabled={busy.remote || !remote || (!safe && !remote.enabled)} onChange={(next) => (next ? updateRemote(withKey) : stopAskingKey())} />
        </Row>
        <Row title="Erişim anahtarı" desc={remote?.api_key ? "Anahtar yalnız şimdi görünür, bir yere kaydet." : remote?.key_count ? `${remote.key_count} anahtar geçerli. Gizli tutuldukları için gösterilmez.` : "Henüz anahtar yok."}>
          {remote?.api_key && (
            <>
              <input readOnly aria-label="Erişim anahtarı" type={showApiKey ? "text" : "password"} value={remote.api_key} className="ui-input set-input w-56 font-mono" />
              <PanelButton icon={showApiKey ? EyeOff : Eye} label={showApiKey ? "Anahtarı gizle" : "Anahtarı göster"} onClick={() => setShowApiKey((v) => !v)} />
              <CopyButton text={remote.api_key} label="Anahtarı kopyala" />
            </>
          )}
          <Button disabled={busy.remote || !safe} onClick={() => updateRemote({ generate_key: true })}>Yeni anahtar</Button>
        </Row>
        <Row id="remote-lan" title="Yerel ağdan erişim" desc={lanText}>
          <Switch
            label="Yerel ağdan erişim"
            checked={remote?.bind_lan}
            disabled={busy.remote || !remote || (!safe && !remote.bind_lan)}
            onChange={async (next) => {
              const ok = !next || (await confirmAction({ title: "Yerel ağa aç", description: "Aynı ağdaki cihazlar erişim anahtarıyla Minus'a bağlanabilecek. Anahtar sorma kapalıysa o da açılır.", confirmText: "Aç", tone: "danger" }));
              if (ok) updateRemote(next ? { bind_lan: true, enabled: true, generate_key: !remote.key_count } : { bind_lan: false });
            }}
          />
        </Row>
        {remote?.disable_tools_remote === false && (
          <Row id="remote-write" title="Telefondan yazma açık" desc="Bağlanan cihaz bu bilgisayarda komut çalıştırabilir. Güvenli eşleştirme gelene kadar kapat.">
            <Button variant="danger" disabled={busy.remote} onClick={() => updateRemote({ disable_tools_remote: true })}>Kapat</Button>
          </Row>
        )}
        <Row id="remote-tunnel" title="İnternetten erişim" desc={!tunnel ? "Bu sürümde açılan adres kapatılamıyor, bu yüzden açılmıyor." : tunnel.running ? "Açık. Minus kapanınca o da kapanır." : "Cloudflare üzerinden geçici bir adres açar."}>
          {tunnel?.running ? (
            <>
              <Mark state="wait" label="İnternete açık" />
              <Button variant="danger" disabled={busy.tunnel} onClick={closeTunnel}>{busy.tunnel ? "Kapanıyor" : "Kapat"}</Button>
            </>
          ) : (
            <Button disabled={busy.tunnel || busy.remote || !tunnel || !safe} onClick={openTunnel}>{busy.tunnel ? "Açılıyor" : "Adres aç"}</Button>
          )}
        </Row>
        {tunnel?.running && (
          <Notice action={tunnel.url && <CopyButton text={tunnel.url} label="Adresi kopyala" />}>
            {tunnel.url ? <code>{tunnel.url}</code> : "Adres bekleniyor."}
          </Notice>
        )}
        {tunnelError && !tunnel?.running && (
          <Notice tone="warn" action={cloudflaredMissing && <CopyButton text={INSTALL} />}>
            {cloudflaredMissing ? <>Önce cloudflared kurulmalı. PowerShell'de çalıştır: <code>{INSTALL}</code></> : tunnelError}
          </Notice>
        )}
      </Module>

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
