import React, { useEffect, useRef, useState } from "react";
import VsCodeOutputBox from "./VsCodeOutputBox.jsx";
import {
  Cpu,
  HardDrive,
  Save,
  RotateCcw,
  Play,
} from "lucide-react";
import { api } from "../../api.js";
import { Panel, Badge, Button, FieldLabel } from "../ui.jsx";
import V4EngineEvalBattle from "./V4EngineEvalBattle.jsx";

export default function V4EngineTab({ toast, status, refreshTick }) {
  const gpu = status?.hardware?.gpu;
  const ram = status?.hardware?.ram;
  const vramEditedRef = useRef(false);

  const [vramForm, setVramForm] = useState({
    model: "Qwen4-35B-A3B",
    model_size_mib: 14500,
    vram_total_mib: gpu?.vram_total_mb || 12288,
    vram_free_mib: gpu ? Math.max(0, (gpu.vram_total_mb || 12288) - (gpu.vram_used_mb || 0)) : 10500,
    ram_free_mib: ram ? Math.max(0, Math.round((ram.total_gb - ram.used_gb) * 1024)) : 24000,
  });
  const [plan, setPlan] = useState(null);

  const [kvSession, setKvSession] = useState("default");
  const [kvSlot, setKvSlot] = useState("0");
  const [kvOut, setKvOut] = useState("");

  const [evalReport, setEvalReport] = useState(null);

  const [battlePrompt, setBattlePrompt] = useState("");
  const [modelA, setModelA] = useState("");
  const [modelB, setModelB] = useState("");
  const [tempA, setTempA] = useState("0.2");
  const [tempB, setTempB] = useState("0.8");
  const [maxTokens, setMaxTokens] = useState("4096");
  const [battleRes, setBattleRes] = useState(null);

  const [busy, setBusy] = useState({});
  const [routeTask, setRouteTask] = useState("interactive");
  const [routeInfo, setRouteInfo] = useState(null);

  const parseNonNegInt = (val, fallback) => {
    if (val === "" || val === null || val === undefined) return fallback;
    const n = Number(val);
    return Number.isFinite(n) ? Math.max(0, Math.floor(n)) : fallback;
  };

  const loadRoute = async (task = routeTask) => {
    setBusy((b) => ({ ...b, route: true }));
    try {
      const r = await api(`/api/engine/route?task=${encodeURIComponent(task)}`);
      if (r.ok) setRouteInfo(r);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, route: false }));
    }
  };

  useEffect(() => {
    loadRoute(routeTask);
  }, [routeTask, refreshTick]);

  useEffect(() => {
    if (vramEditedRef.current) return;
    const next = {};
    if (gpu?.vram_total_mb) {
      next.vram_total_mib = Math.round(gpu.vram_total_mb);
      next.vram_free_mib = Math.max(0, Math.round(gpu.vram_total_mb - (gpu.vram_used_mb || 0)));
    }
    if (ram?.total_gb != null && ram?.used_gb != null) {
      next.ram_free_mib = Math.max(0, Math.round((ram.total_gb - ram.used_gb) * 1024));
    }
    if (Object.keys(next).length > 0) {
      setVramForm((prev) => ({ ...prev, ...next }));
    }
  }, [gpu?.vram_total_mb, gpu?.vram_used_mb, ram?.total_gb, ram?.used_gb]);

  const calcVram = async () => {
    setBusy((b) => ({ ...b, vram: true }));
    try {
      const modelSize = parseNonNegInt(vramForm.model_size_mib, 14000);
      const vramTotal = parseNonNegInt(vramForm.vram_total_mib, 12288);
      const vramFree = parseNonNegInt(vramForm.vram_free_mib, 0);
      const ramFree = parseNonNegInt(vramForm.ram_free_mib, 24000);
      const r = await api("/api/engine/offload-plan", {
        method: "POST",
        body: JSON.stringify({
          model: vramForm.model,
          model_size_mib: modelSize,
          vram_total_mib: vramTotal,
          vram_free_mib: vramFree,
          ram_free_mib: ramFree,
        }),
      });
      if (!r.ok) {
        toast?.(r.error || "Geçersiz VRAM/model değerleri.", "err");
        return;
      }
      setPlan(r.plan || r);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, vram: false }));
    }
  };

  const kvAction = async (mode) => {
    const rawSlot = String(kvSlot ?? "").trim();
    const parsedSlot = rawSlot === "" ? 0 : Number(rawSlot);
    if (!Number.isInteger(parsedSlot) || parsedSlot < 0) {
      toast?.("Geçersiz slot: 0 veya pozitif bir tam sayı girin.", "err");
      return;
    }
    setBusy((b) => ({ ...b, kv: true }));
    try {
      const r = await api(`/api/engine/kv-slot/${encodeURIComponent(mode)}`, {
        method: "POST",
        body: JSON.stringify({ session_id: kvSession.trim() || "default", slot_id: parsedSlot }),
      });
      setKvOut(JSON.stringify(r, null, 2));
      toast?.(
        r.ok ? (mode === "save" ? "Konuşma hafızası kaydedildi." : "Konuşma hafızası geri yüklendi.") : r.error || "Hata",
        r.ok ? "ok" : "err"
      );
    } catch (e) {
      setKvOut(`Hata: ${e.message}`);
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, kv: false }));
    }
  };

  const battleAbortRef = useRef(null);
  const evalAbortRef = useRef(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      battleAbortRef.current?.abort();
      evalAbortRef.current?.abort();
    };
  }, []);

  const runEval = async () => {
    evalAbortRef.current?.abort();
    const controller = new AbortController();
    evalAbortRef.current = controller;
    setBusy((b) => ({ ...b, eval: true }));
    try {
      const r = await api("/api/eval/run", { signal: controller.signal });
      if (!mountedRef.current || evalAbortRef.current !== controller) return;
      const rep = r.report || r;
      setEvalReport(rep);
      if (r?.ok === false || rep?.passed === false) {
        toast?.(r?.error || "Kalite testlerinde hata tespit edildi.", "err");
      } else {
        toast?.("Tüm kalite testleri geçti.", "ok");
      }
    } catch (e) {
      if (e?.name === "AbortError" || !mountedRef.current) return;
      toast?.(e.message, "err");
    } finally {
      if (mountedRef.current && evalAbortRef.current === controller) {
        setBusy((b) => ({ ...b, eval: false }));
        evalAbortRef.current = null;
      }
    }
  };

  const runBattle = async () => {
    if (!battlePrompt.trim()) return toast?.("Karşılaştırma için bir prompt gir.", "err");
    battleAbortRef.current?.abort();
    const controller = new AbortController();
    battleAbortRef.current = controller;
    setBusy((b) => ({ ...b, battle: true }));
    setBattleRes(null);
    try {
      const parsedTempA = Number(tempA);
      const parsedTempB = Number(tempB);
      const parsedMax = Number(maxTokens);
      const r = await api("/api/battle/compare", {
        method: "POST",
        signal: controller.signal,
        body: JSON.stringify({
          prompt: battlePrompt.trim(),
          model_a: modelA.trim() || undefined,
          model_b: modelB.trim() || undefined,
          temp_a: Number.isFinite(parsedTempA) ? parsedTempA : 0.2,
          temp_b: Number.isFinite(parsedTempB) ? parsedTempB : 0.8,
          max_tokens: Number.isFinite(parsedMax) && parsedMax > 0 ? Math.floor(parsedMax) : 4096,
        }),
      });
      if (!mountedRef.current || battleAbortRef.current !== controller) return;
      setBattleRes(r);
      if (!r.ok) {
        toast?.(r.error || "Karşılaştırma başarısız.", "err");
      }
    } catch (e) {
      if (e?.name === "AbortError" || !mountedRef.current) return;
      toast?.(e.message, "err");
    } finally {
      if (mountedRef.current && battleAbortRef.current === controller) {
        setBusy((b) => ({ ...b, battle: false }));
        battleAbortRef.current = null;
      }
    }
  };

  return (
    <div className="space-y-4">
      {/* Row 0: EngineRouter Live Decision */}
      <Panel className="p-4 flex flex-wrap items-center justify-between gap-2.5">
        <div className="flex flex-wrap items-center gap-2 min-w-0">
          <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
            <Cpu className="w-4 h-4 text-[var(--accent-text)]" />
          </span>
          <span className="text-xs font-semibold text-[var(--text-primary)]">
            Aktif Motor Yönlendirici
          </span>
          <select
            value={routeTask}
            onChange={(e) => setRouteTask(e.target.value)}
            className="ui-input !h-8 !py-0 !rounded-xl text-xs"
          >
            <option value="interactive">Sohbet (Hızlı)</option>
            <option value="deep_reasoning">Derin Düşünme</option>
            <option value="fast_summary">Hızlı Özet</option>
            <option value="embedding">Anlam Arama</option>
            <option value="vision">Görsel Okuma</option>
          </select>
          {routeInfo?.selected ? (
            <>
              <Badge tone="success">{routeInfo.selected.name}</Badge>
              <Badge tone="neutral">{routeInfo.decision?.model || "-"}</Badge>
              <Badge tone="info">efor: {routeInfo.decision?.reasoning_effort || "-"}</Badge>
              <Badge tone="neutral" className="tabular">max: {routeInfo.decision?.max_tokens ?? 0}</Badge>
            </>
          ) : routeInfo ? (
            <Badge tone="warning">{routeInfo.reason || "Aktif motor yok"}</Badge>
          ) : null}
        </div>
        <Button
          size="xs"
          variant="secondary"
          disabled={busy.route}
          onClick={() => loadRoute(routeTask)}
          className="!h-8 !rounded-xl shrink-0"
        >
          <RotateCcw className="w-3.5 h-3.5" />
          Yenile
        </Button>
      </Panel>

      {/* Row 1: VRAM Planner + KV Slot */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
        <Panel className="lg:col-span-7 p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
                <Cpu className="w-4 h-4 text-[var(--accent-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Bellek & Katman Dağıtım Planlayıcı
              </h3>
            </div>
            <Button
              size="xs"
              variant="accentSoft"
              disabled={busy.vram}
              onClick={calcVram}
              className="!h-8 !rounded-xl shrink-0"
            >
              <Play className="w-3 h-3 fill-current" />
              Hesapla
            </Button>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-5 gap-2.5">
            <div className="col-span-2 sm:col-span-1">
              <FieldLabel>Model Adı</FieldLabel>
              <input
                value={vramForm.model}
                onChange={(e) => setVramForm({ ...vramForm, model: e.target.value })}
                className="w-full ui-input !h-9 !rounded-xl text-xs"
              />
            </div>
            <div>
              <FieldLabel>Model Boyutu (MiB)</FieldLabel>
              <input
                type="number"
                min="1"
                value={vramForm.model_size_mib}
                onChange={(e) => setVramForm({ ...vramForm, model_size_mib: e.target.value })}
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs tabular"
              />
            </div>
            <div>
              <FieldLabel>Toplam VRAM (MiB)</FieldLabel>
              <input
                type="number"
                min="0"
                value={vramForm.vram_total_mib}
                onChange={(e) => { vramEditedRef.current = true; setVramForm({ ...vramForm, vram_total_mib: e.target.value }); }}
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs tabular"
              />
            </div>
            <div>
              <FieldLabel>Boş VRAM (MiB)</FieldLabel>
              <input
                type="number"
                min="0"
                value={vramForm.vram_free_mib}
                onChange={(e) => { vramEditedRef.current = true; setVramForm({ ...vramForm, vram_free_mib: e.target.value }); }}
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs tabular"
              />
            </div>
            <div>
              <FieldLabel>Boş RAM (MiB)</FieldLabel>
              <input
                type="number"
                min="0"
                value={vramForm.ram_free_mib}
                onChange={(e) => { vramEditedRef.current = true; setVramForm({ ...vramForm, ram_free_mib: e.target.value }); }}
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs tabular"
              />
            </div>
          </div>

          {plan && (
            <div className="p-3.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] space-y-2.5 text-[11.5px]">
              <div className="flex flex-wrap items-center gap-1.5">
                {plan.model_family && <Badge tone="accent">Aile: {plan.model_family}</Badge>}
                {plan.n_gpu_layers !== undefined && (
                  <Badge tone="info" className="tabular">GPU Katmanı: {plan.n_gpu_layers}</Badge>
                )}
                {plan.ctx_size !== undefined && (
                  <Badge tone="neutral" className="tabular">Hafıza Penceresi: {Number(plan.ctx_size).toLocaleString("tr-TR")}</Badge>
                )}
                {plan.flash_attn !== undefined && (
                  <Badge tone={plan.flash_attn ? "success" : "neutral"}>
                    Hızlı Dikkat: {plan.flash_attn ? "Açık" : "Kapalı"}
                  </Badge>
                )}
                {plan.mtp && (
                  <Badge tone={plan.mtp.enabled ? "success" : "neutral"}>
                    Hızlı Yazım (MTP): {plan.mtp.enabled ? `Aktif (d=${plan.mtp.draft_depth})` : plan.mtp.supported ? "Hazır" : "Yok"}
                  </Badge>
                )}
              </div>
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[10.5px] font-mono tabular">
                <div className="px-2.5 py-2 rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
                  <span className="text-[var(--text-muted)]">Hafıza: </span>
                  <span>{plan.cache_type_k || "—"}/{plan.cache_type_v || "—"}</span>
                </div>
                <div className="px-2.5 py-2 rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
                  <span className="text-[var(--text-muted)]">Toplu İşlem: </span>
                  <span>{plan.batch_size ?? "—"}/{plan.ubatch_size ?? "—"}</span>
                </div>
                <div className="px-2.5 py-2 rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
                  <span className="text-[var(--text-muted)]">İş Parçacığı: </span>
                  <span>{plan.threads ?? "—"}</span>
                </div>
                <div className="px-2.5 py-2 rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
                  <span className="text-[var(--text-muted)]">Sıcaklık: </span>
                  <span>{plan.temperature ?? "—"} · p={plan.top_p ?? "—"}</span>
                </div>
              </div>
              {Array.isArray(plan.notes) && plan.notes.length > 0 && (
                <ul className="space-y-1 text-[11px] text-[var(--text-secondary)] list-disc pl-4">
                  {plan.notes.map((n, idx) => (
                    <li key={idx}>{n}</li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </Panel>

        <Panel className="lg:col-span-5 p-4 space-y-3.5">
          <div className="flex items-center gap-2.5 min-h-[32px]">
            <span className="w-8 h-8 rounded-xl bg-[var(--info-soft)] border border-[var(--info-border)] flex items-center justify-center shrink-0">
              <HardDrive className="w-4 h-4 text-[var(--info-text)]" />
            </span>
            <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
              Konuşma Hafızası Kayıt Yönetimi
            </h3>
          </div>
          <div className="grid grid-cols-3 gap-2.5">
            <div className="col-span-2">
              <FieldLabel>Oturum Adı</FieldLabel>
              <input
                value={kvSession}
                onChange={(e) => setKvSession(e.target.value)}
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
              />
            </div>
            <div>
              <FieldLabel>Kayıt No</FieldLabel>
              <input
                type="number"
                min="0"
                step="1"
                value={kvSlot}
                onChange={(e) => setKvSlot(e.target.value)}
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs tabular"
              />
            </div>
          </div>
          <div className="flex items-center gap-2">
            <Button
              size="xs"
              variant="accentSoft"
              className="flex-1 !h-8 !rounded-xl"
              disabled={busy.kv}
              onClick={() => kvAction("save")}
            >
              <Save className="w-3.5 h-3.5" />
              Hafızayı Kaydet
            </Button>
            <Button
              size="xs"
              variant="secondary"
              className="flex-1 !h-8 !rounded-xl"
              disabled={busy.kv}
              onClick={() => kvAction("restore")}
            >
              <RotateCcw className="w-3.5 h-3.5" />
              Geri Yükle
            </Button>
          </div>
          {kvOut && (
            <VsCodeOutputBox
              text={kvOut}
              language="terminal"
              label="KV Önbellek Çıktısı"
              maxHeightClass="max-h-28"
            />
          )}
        </Panel>
      </div>

      <V4EngineEvalBattle
        evalReport={evalReport} runEval={runEval}
        battlePrompt={battlePrompt} setBattlePrompt={setBattlePrompt}
        battleRes={battleRes} modelA={modelA} setModelA={setModelA}
        modelB={modelB} setModelB={setModelB}
        tempA={tempA} setTempA={setTempA}
        tempB={tempB} setTempB={setTempB}
        maxTokens={maxTokens} setMaxTokens={setMaxTokens}
        runBattle={runBattle} busy={busy}
      />
    </div>
  );
}
