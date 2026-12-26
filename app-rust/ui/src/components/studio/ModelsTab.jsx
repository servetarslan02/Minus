import React, { useMemo, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  Activity,
  ChevronDown,
  Cpu,
  Database,
  Gauge,
  HardDrive,
  Layers,
  Play,
  RotateCcw,
  Save,
  Sliders,
  Sparkles,
  Square,
  Thermometer,
  Zap,
} from "lucide-react";
import { Badge, Button, SegmentedControl, StatusDot } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { EmptyState, SearchInput } from "./StudioPrimitives.jsx";
import ModelTelemetryDeck from "./ModelTelemetryDeck.jsx";
import ModelAdvancedCard from "./ModelAdvancedCard.jsx";
import CloudProvidersCard from "./CloudProvidersCard.jsx";

const CTX_PRESETS = [
  { label: "16K", val: "16384" },
  { label: "32K", val: "32768" },
  { label: "64K", val: "65536" },
  { label: "128K", val: "131072" },
  { label: "256K", val: "262144" },
];

const EFFORT_OPTIONS = [
  { value: "off", label: "Kapalı", sub: "Anında yanıt" },
  { value: "low", label: "Düşük", sub: "Hızlı & hafif" },
  { value: "high", label: "Yüksek", sub: "Derin analiz" },
  { value: "xhigh", label: "Maksimum", sub: "Tam muhakeme" },
];

const SAMPLING_PRESETS = [
  { label: "Hassas (Kod)", temp: "0.2", topP: "0.85", topK: "40" },
  { label: "Dengeli", temp: "0.7", topP: "0.95", topK: "64" },
  { label: "Yaratıcı", temp: "1.0", topP: "0.98", topK: "80" },
];

const KV_TYPES = ["f16", "q8_0", "q4_0"];

export default function ModelsTab({
  status,
  modelsData,
  selectedModel,
  modelForm,
  setModelForm,
  selectModelForEdit,
  iniRaw,
  setIniRaw,
  saveModelConfig,
  saveIniRaw,
  svcAction,
  isBusy,
  toast,
  onRefreshStatus,
}) {
  const [modelSearch, setModelSearch] = useState("");
  const [iniRawMode, setIniRawMode] = useState(false);
  const [showAdvModel, setShowAdvModel] = useState(false);
  const [modelView, setModelView] = useState("local");

  const gpu = status?.hardware?.gpu;
  const ram = status?.hardware?.ram;
  const cpu = status?.hardware?.cpu;
  const disk = status?.hardware?.disk;
  const llamaUp = status?.services?.llama_server?.running;
  const agentUp = status?.services?.agent_api?.running;
  const strataUp = status?.services?.strata?.running;

  const vramPct = gpu?.vram_total_mb > 0 ? Math.min(100, Math.round((gpu.vram_used_mb / gpu.vram_total_mb) * 100)) : 0;
  const gpuPct = gpu ? Math.min(100, Math.round(gpu.util_pct || 0)) : 0;
  const gpuMemPct = gpu ? Math.min(100, Math.round(gpu.mem_util_pct || 0)) : 0;
  const ramPct = ram?.total_gb > 0 ? Math.min(100, Math.round((ram.used_gb / ram.total_gb) * 100)) : 0;
  const cpuPct = cpu ? Math.min(100, Math.round(cpu.util_pct || 0)) : 0;
  const diskPct = disk?.total_gb > 0 ? Math.min(100, Math.round((disk.used_gb / disk.total_gb) * 100)) : 0;

  const filteredModels = useMemo(() => {
    const q = modelSearch.trim().toLowerCase();
    return (modelsData?.models || []).filter(
      (m) =>
        !q ||
        (m.name || "").toLowerCase().includes(q) ||
        (m.id || "").toLowerCase().includes(q) ||
        (m.quant || "").toLowerCase().includes(q)
    );
  }, [modelsData, modelSearch]);

  const tempVal = Math.min(2, Math.max(0, Number(modelForm.temp ?? 0.8) || 0));
  const topPVal = Math.min(1, Math.max(0.05, Number(modelForm["top-p"] ?? 0.95) || 0.95));
  const topKVal = Math.min(200, Math.max(1, Number(modelForm["top-k"] ?? 64) || 64));

  return (
    <div className="h-full min-h-0 flex flex-col gap-2.5">
      {/* Hardware Telemetry & Service Control Deck */}
      <ModelTelemetryDeck
        modelsData={modelsData}
        llamaUp={llamaUp}
        agentUp={agentUp}
        strataUp={strataUp}
        gpu={gpu}
        cpu={cpu}
        ram={ram}
        disk={disk}
        vramPct={vramPct}
        gpuPct={gpuPct}
        gpuMemPct={gpuMemPct}
        cpuPct={cpuPct}
        ramPct={ramPct}
        diskPct={diskPct}
        isBusy={isBusy}
        svcAction={svcAction}
        iniRawMode={iniRawMode}
        setIniRawMode={setIniRawMode}
      />

      <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
        <SegmentedControl
          value={modelView}
          onChange={setModelView}
          options={[
            { value: "local", label: "Yerel Modeller & Context" },
            { value: "cloud", label: "Bulut API Geçidi (Gemini · OpenAI · Claude · CF)" },
          ]}
        />
        {status?.active?.cloud_provider && (
          <Badge tone="accent">
            Bulut Aktif: {status.active.cloud_name || status.active.cloud_provider} ({status.active.model})
          </Badge>
        )}
      </div>

      {modelView === "cloud" ? (
        <div className="flex-1 min-h-0 overflow-y-auto pr-0.5">
          <CloudProvidersCard
            onActivated={() => {
              onRefreshStatus?.();
            }}
            toast={toast}
          />
        </div>
      ) : iniRawMode ? (
        <div className="flex-1 min-h-0 flex flex-col rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
          <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/40 flex items-center justify-between shrink-0">
            <span className="font-mono text-[13px] font-semibold">modeller.ini</span>
            <Button size="sm" variant="primary" disabled={isBusy("saveIni")} onClick={saveIniRaw}>
              <Save className="w-3.5 h-3.5" />
              Kaydet ve Sunucuyu Yenile
            </Button>
          </div>
          <div className="flex-1 min-h-0 p-3.5 flex flex-col">
            <textarea
              value={iniRaw}
              onChange={(e) => setIniRaw(e.target.value)}
              spellCheck={false}
              className="flex-1 min-h-0 w-full h-full font-mono text-[13px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-3.5 outline-none focus:border-[var(--accent-border)] resize-none"
            />
          </div>
        </div>
      ) : (
        /* Unified Framed Master-Detail Model Workbench */
        <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 lg:grid-cols-12">
          {/* Left Pane: Model Library */}
          <div className="lg:col-span-4 min-h-0 border-b lg:border-b-0 lg:border-r border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40 flex flex-col">
            <div className="p-2.5 border-b border-[var(--border-subtle)] shrink-0">
              <SearchInput
                value={modelSearch}
                onChange={setModelSearch}
                placeholder="Model veya quant ara…"
              />
            </div>
            <div className="flex-1 min-h-0 overflow-y-auto divide-y divide-[var(--border-subtle)]">
              {filteredModels.length === 0 ? (
                <div className="p-4">
                  <EmptyState icon={Cpu} title="Model bulunamadı" desc="HF Hub taramasını yenile." />
                </div>
              ) : (
                filteredModels.map((m) => {
                  const active = selectedModel?.id === m.id && selectedModel?.path === m.path;
                  const isRunning = m.in_ini && m.in_ini === modelsData?.active?.model;
                  return (
                    <button
                      key={`${m.id}-${m.path}`}
                      type="button"
                      onClick={() => selectModelForEdit(m)}
                      className={`relative w-full text-left px-3.5 py-2.5 transition cursor-pointer ${
                        active
                          ? "bg-[var(--accent-soft)]/70"
                          : "hover:bg-[var(--bg-hover)]/70"
                      }`}
                    >
                      {active && (
                        <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--accent)]" />
                      )}
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-2 min-w-0">
                          <StatusDot state={isRunning ? "on" : "off"} className="w-2 h-2 shrink-0" />
                          <span className="text-[13.5px] font-semibold truncate">{m.name}</span>
                        </div>
                        {isRunning ? (
                          <Badge tone="accent">Aktif</Badge>
                        ) : m.missing_on_disk ? (
                          <Badge tone="warn">Yok</Badge>
                        ) : !m.is_complete ? (
                          <Badge tone="danger">Eksik</Badge>
                        ) : null}
                      </div>
                      <div className="flex items-center gap-2 mt-1 text-[12px] font-mono text-[var(--text-muted)] pl-4">
                        <span className="px-1.5 py-0.5 rounded bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                          {m.quant}
                        </span>
                        <span>{m.size_gb} GB</span>
                        <span>·</span>
                        <span>{m.shards} parça</span>
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          </div>

          {/* Right Pane: Redesigned Model Inspector */}
          <div className="lg:col-span-8 min-h-0 flex flex-col">
            {selectedModel ? (
              <>
                {/* Inspector Header */}
                <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex flex-wrap items-center justify-between gap-2 shrink-0">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <h3 className="text-[15.5px] font-semibold tracking-tight truncate">
                        {selectedModel.name}
                      </h3>
                      <Badge tone="neutral">{selectedModel.quant}</Badge>
                      <span className="hidden md:inline text-[12px] font-mono text-[var(--text-muted)] truncate">
                        {modelForm.id} · {selectedModel.size_gb} GB
                      </span>
                    </div>
                  </div>
                  <div className="flex items-center gap-2 shrink-0">
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={isBusy("saveModel")}
                      onClick={() => saveModelConfig(false)}
                    >
                      <Save className="w-3.5 h-3.5" />
                      Kaydet
                    </Button>
                    <Button
                      size="sm"
                      variant="primary"
                      disabled={isBusy("saveModel")}
                      onClick={() => saveModelConfig(true)}
                    >
                      <Play className="w-3.5 h-3.5 fill-current" />
                      Aktifleştir
                    </Button>
                  </div>
                </div>

                {/* Inspector Body — dış ekrana uyumlu, rahat okunur düzen */}
                <div className="flex-1 min-h-0 overflow-y-auto p-3.5 space-y-2.5">
                  {/* Card 1: Context & Max Tokens */}
                  <div className="p-3.5 rounded-xl bg-[var(--bg-canvas)]/60 border border-[var(--border-subtle)] space-y-2.5">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <Gauge className="w-4 h-4 text-[var(--accent-text)]" />
                        <span className="text-[13.5px] font-semibold">Bağlam & Çıktı Sınırları</span>
                      </div>
                      <div className="flex items-center gap-1">
                        {CTX_PRESETS.map((p) => {
                          const sel = String(modelForm["ctx-size"] || "") === p.val;
                          return (
                            <button
                              key={p.val}
                              type="button"
                              onClick={() => setModelForm({ ...modelForm, "ctx-size": p.val })}
                              className={`px-2.5 py-1 rounded-md text-[12.5px] font-mono font-medium border transition cursor-pointer ${
                                sel
                                  ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                                  : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                              }`}
                            >
                              {p.label}
                            </button>
                          );
                        })}
                      </div>
                    </div>

                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                      <div className="space-y-1">
                        <div className="flex items-center justify-between text-[13px]">
                          <span className="font-medium text-[var(--text-secondary)]">Özel Context (ctx-size)</span>
                          <span className="text-[12px] font-mono text-[var(--text-muted)]">
                            {Number(modelForm["ctx-size"] || 0).toLocaleString("tr-TR")} token
                          </span>
                        </div>
                        <input
                          value={modelForm["ctx-size"] || ""}
                          onChange={(e) => setModelForm({ ...modelForm, "ctx-size": e.target.value })}
                          className="w-full ui-input font-mono text-[14px] !py-1.5"
                        />
                      </div>
                      <div className="space-y-1">
                        <div className="flex items-center justify-between text-[13px]">
                          <span className="font-medium text-[var(--text-secondary)]">Maks. Yanıt (max_tokens)</span>
                          <span className="text-[12px] text-[var(--text-muted)]">üst sınır</span>
                        </div>
                        <input
                          value={modelForm.max_tokens || ""}
                          onChange={(e) => setModelForm({ ...modelForm, max_tokens: e.target.value })}
                          className="w-full ui-input font-mono text-[14px] !py-1.5"
                        />
                      </div>
                    </div>
                  </div>

                  {/* Card 2: Reasoning Effort (Tactile 4-Card Selector) */}
                  <div className="p-3.5 rounded-xl bg-[var(--bg-canvas)]/60 border border-[var(--border-subtle)] space-y-2">
                    <div className="flex items-center gap-2">
                      <Sparkles className="w-4 h-4 text-[var(--accent-text)]" />
                      <span className="text-[13.5px] font-semibold">Düşünme Eforu (Qwen4 Reasoning)</span>
                    </div>
                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                      {EFFORT_OPTIONS.map((opt) => {
                        const active = (modelForm["reasoning-effort"] || "high") === opt.value;
                        return (
                          <button
                            key={opt.value}
                            type="button"
                            onClick={() => setModelForm({ ...modelForm, "reasoning-effort": opt.value })}
                            className={`px-3 py-2 rounded-lg border text-left transition cursor-pointer ${
                              active
                                ? "bg-[var(--accent-soft)] border-[var(--accent-border)]"
                                : "bg-[var(--bg-surface)] border-[var(--border)] hover:bg-[var(--bg-hover)]"
                            }`}
                          >
                            <div className="flex items-center justify-between gap-1">
                              <span
                                className={`text-[13.5px] font-semibold ${
                                  active ? "text-[var(--accent-text)]" : "text-[var(--text-primary)]"
                                }`}
                              >
                                {opt.label}
                              </span>
                              <span className="text-[11.5px] font-mono text-[var(--text-muted)]">
                                {opt.value}
                              </span>
                            </div>
                            <div className="text-[12px] text-[var(--text-muted)] mt-0.5 truncate">
                              {opt.sub}
                            </div>
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  {/* Card 3: Sampling Sliders + Presets */}
                  <div className="p-3.5 rounded-xl bg-[var(--bg-canvas)]/60 border border-[var(--border-subtle)] space-y-2.5">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <Sliders className="w-4 h-4 text-[var(--info-text)]" />
                        <span className="text-[13.5px] font-semibold">Örnekleme (Sampling)</span>
                      </div>
                      <div className="flex items-center gap-1">
                        {SAMPLING_PRESETS.map((pr) => (
                          <button
                            key={pr.label}
                            type="button"
                            onClick={() =>
                              setModelForm({
                                ...modelForm,
                                temp: pr.temp,
                                "top-p": pr.topP,
                                "top-k": pr.topK,
                              })
                            }
                            className="px-2.5 py-1 rounded-md text-[12px] font-medium bg-[var(--bg-surface)] border border-[var(--border)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--accent-border)] transition cursor-pointer"
                          >
                            {pr.label}
                          </button>
                        ))}
                      </div>
                    </div>

                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-3.5">
                      {/* Temperature */}
                      <div className="space-y-1">
                        <div className="flex items-center justify-between text-[13px]">
                          <span className="text-[var(--text-secondary)] font-medium">Temperature</span>
                          <span className="font-mono font-semibold text-[var(--accent-text)] tabular">
                            {tempVal.toFixed(2)}
                          </span>
                        </div>
                        <input
                          type="range"
                          min="0"
                          max="2"
                          step="0.05"
                          value={tempVal}
                          onChange={(e) => setModelForm({ ...modelForm, temp: e.target.value })}
                          className="w-full accent-[var(--accent)] cursor-pointer"
                        />
                      </div>

                      {/* Top-P */}
                      <div className="space-y-1">
                        <div className="flex items-center justify-between text-[13px]">
                          <span className="text-[var(--text-secondary)] font-medium">Top-P</span>
                          <span className="font-mono font-semibold text-[var(--accent-text)] tabular">
                            {topPVal.toFixed(2)}
                          </span>
                        </div>
                        <input
                          type="range"
                          min="0.05"
                          max="1"
                          step="0.01"
                          value={topPVal}
                          onChange={(e) => setModelForm({ ...modelForm, "top-p": e.target.value })}
                          className="w-full accent-[var(--accent)] cursor-pointer"
                        />
                      </div>

                      {/* Top-K */}
                      <div className="space-y-1">
                        <div className="flex items-center justify-between text-[13px]">
                          <span className="text-[var(--text-secondary)] font-medium">Top-K</span>
                          <span className="font-mono font-semibold text-[var(--accent-text)] tabular">
                            {topKVal}
                          </span>
                        </div>
                        <input
                          type="range"
                          min="1"
                          max="200"
                          step="1"
                          value={topKVal}
                          onChange={(e) => setModelForm({ ...modelForm, "top-k": e.target.value })}
                          className="w-full accent-[var(--accent)] cursor-pointer"
                        />
                      </div>
                    </div>
                  </div>

                  {/* Card 4: Collapsible Advanced Hardware & KV Cache */}
                  <div className="rounded-xl bg-[var(--bg-canvas)]/60 border border-[var(--border-subtle)] overflow-hidden">
                    <button
                      type="button"
                      onClick={() => setShowAdvModel((v) => !v)}
                      className="w-full px-3.5 py-2.5 flex items-center justify-between text-[13px] font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer"
                    >
                      <span className="flex items-center gap-2">
                        <Zap className="w-4 h-4 text-[var(--warning-text)]" />
                        Gelişmiş Donanım & KV Cache
                      </span>
                      <div className="flex items-center gap-2">
                        <span className="text-[11.5px] font-mono text-[var(--text-muted)]">
                          GPU:{modelForm["n-gpu-layers"] || "auto"} · KV:{modelForm["cache-type-k"] || "q4_0"}/{modelForm["cache-type-v"] || "q4_0"}
                        </span>
                        <ChevronDown
                          className={`w-4 h-4 transition-transform duration-200 ${
                            showAdvModel ? "rotate-180" : ""
                          }`}
                        />
                      </div>
                    </button>
                    <AnimatePresence initial={false}>
                      {showAdvModel && (
                        <ModelAdvancedCard
                          modelForm={modelForm}
                          setModelForm={setModelForm}
                          kvTypes={KV_TYPES}
                        />
                      )}
                    </AnimatePresence>
                  </div>
                </div>
              </>
            ) : (
              <div className="p-8 flex-1 flex items-center justify-center">
                <EmptyState icon={Cpu} title="Sol taraftan bir model seç" />
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
