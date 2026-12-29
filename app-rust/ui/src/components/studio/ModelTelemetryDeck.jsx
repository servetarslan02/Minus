import React from "react";
import { motion } from "framer-motion";
import {
  Activity,
  Cpu,
  Database,
  HardDrive,
  Layers,
  Play,
  RotateCcw,
  Square,
  Thermometer,
} from "lucide-react";
import { Badge, SegmentedControl, StatusDot } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";

export default function ModelTelemetryDeck({
  modelsData,
  llamaUp,
  agentUp,
  strataUp,
  strataManaged,
  strataPort = 18500,
  gpu,
  cpu,
  ram,
  disk,
  vramPct,
  gpuPct,
  gpuMemPct,
  cpuPct,
  ramPct,
  diskPct,
  isBusy,
  svcAction,
  iniRawMode,
  setIniRawMode,
}) {
  const tempPct = gpu?.temp_c !== undefined ? Math.min(100, Math.max(0, Math.round((gpu.temp_c / 95) * 100))) : 0;
  const engineUp = Boolean(llamaUp || strataUp);

  return (
    <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden shrink-0">
      <div className="h-10 px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/40 flex items-center justify-between gap-2">
        <div className="flex items-center gap-2.5 min-w-0">
          <StatusDot state={engineUp ? "on" : "off"} pulse={engineUp} className="w-2.5 h-2.5 shrink-0" />
          <span className="text-[13.5px] font-semibold truncate">
            {modelsData?.active?.model || "Aktif model yok"}
          </span>
          {gpu?.name && (
            <span
              className="hidden sm:inline text-[12px] font-mono text-[var(--text-secondary)] truncate"
              title={gpu.name}
            >
              · {gpu.name.replace("NVIDIA GeForce ", "")}
            </span>
          )}
        </div>
        <Badge tone="success" className="text-[11px] px-2.5 py-0.5 shrink-0">Canlı · 6sn</Badge>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 divide-y sm:divide-y-0 sm:divide-x divide-[var(--border-subtle)]">
        <div className="px-3.5 py-2.5 space-y-1.5">
          <div className="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
            <span className="flex items-center gap-1.5 font-medium">
              <HardDrive className="w-3.5 h-3.5 text-[var(--accent-text)]" />
              VRAM
            </span>
            <span className="font-mono font-semibold tabular text-[var(--text-secondary)]">%{vramPct}</span>
          </div>
          <div className="text-[13.5px] font-mono font-semibold tabular truncate">
            {gpu ? `${(Number(gpu.vram_used_mb || 0) / 1024).toFixed(1)}/${(Number(gpu.vram_total_mb || 0) / 1024).toFixed(0)}G` : "—"}
          </div>
          <div className="h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden">
            <motion.div
              initial={false}
              animate={{
                width: `${vramPct}%`,
                backgroundColor:
                  vramPct > 85 ? "var(--danger)" : vramPct > 70 ? "var(--warning)" : "var(--accent)",
              }}
              transition={{ duration: 0.4, ease: EASE_OUT_EXPO }}
              className="h-full rounded-full"
            />
          </div>
        </div>

        <div className="px-3.5 py-2.5 space-y-1.5">
          <div className="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
            <span className="flex items-center gap-1.5 font-medium">
              <Activity className="w-3.5 h-3.5 text-[var(--info-text)]" />
              GPU
            </span>
            <span className="font-mono font-semibold tabular text-[var(--text-secondary)]">%{gpuPct}</span>
          </div>
          <div className="text-[13.5px] font-mono font-semibold tabular truncate">
            {gpu ? `${Number(gpu.power_w || 0).toFixed(0)}W · ${Math.round(gpu.clock_mhz || 0)}MHz` : "—"}
          </div>
          <div className="h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden">
            <motion.div
              initial={false}
              animate={{ width: `${gpuPct}%` }}
              transition={{ duration: 0.4, ease: EASE_OUT_EXPO }}
              className="h-full rounded-full bg-[var(--info)]"
            />
          </div>
        </div>

        <div className="px-3.5 py-2.5 space-y-1.5">
          <div className="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
            <span className="flex items-center gap-1.5 font-medium">
              <Thermometer className="w-3.5 h-3.5 text-[var(--warning-text)]" />
              Isı
            </span>
            {gpu?.temp_c !== undefined && (
              <span
                className="text-[11px] font-mono font-semibold"
                style={{
                  color:
                    gpu.temp_c >= 80
                      ? "var(--danger-text)"
                      : gpu.temp_c >= 65
                        ? "var(--warning-text)"
                        : "var(--success-text)",
                }}
              >
                {gpu.temp_c >= 80 ? "Sıcak" : gpu.temp_c >= 65 ? "Ilık" : "Serin"}
              </span>
            )}
          </div>
          <div className="flex items-baseline justify-between gap-1.5 truncate">
            <span className="text-[13.5px] font-mono font-semibold tabular">
              {gpu?.temp_c !== undefined ? `${Math.round(gpu.temp_c)} °C` : "—"}
            </span>
            <span className="text-[11px] font-mono tabular text-[var(--text-muted)] truncate">
              Bant %{gpuMemPct}
            </span>
          </div>
          <div className="h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden">
            <motion.div
              initial={false}
              animate={{
                width: `${tempPct}%`,
                backgroundColor:
                  (gpu?.temp_c ?? 0) >= 80
                    ? "var(--danger)"
                    : (gpu?.temp_c ?? 0) >= 65
                      ? "var(--warning)"
                      : "var(--success)",
              }}
              transition={{ duration: 0.4, ease: EASE_OUT_EXPO }}
              className="h-full rounded-full"
            />
          </div>
        </div>

        <div className="px-3.5 py-2.5 space-y-1.5">
          <div className="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
            <span className="flex items-center gap-1.5 font-medium">
              <Cpu className="w-3.5 h-3.5 text-[var(--accent-text)]" />
              CPU
            </span>
            <span className="font-mono font-semibold tabular text-[var(--text-secondary)]">%{cpuPct}</span>
          </div>
          <div className="text-[13.5px] font-mono font-semibold tabular truncate">
            {cpu ? `${cpu.cores || "—"} çekirdek` : "—"}
          </div>
          <div className="h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden">
            <motion.div
              initial={false}
              animate={{
                width: `${cpuPct}%`,
                backgroundColor:
                  cpuPct > 85 ? "var(--danger)" : cpuPct > 65 ? "var(--warning)" : "var(--accent)",
              }}
              transition={{ duration: 0.4, ease: EASE_OUT_EXPO }}
              className="h-full rounded-full"
            />
          </div>
        </div>

        <div className="px-3.5 py-2.5 space-y-1.5">
          <div className="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
            <span className="flex items-center gap-1.5 font-medium">
              <Layers className="w-3.5 h-3.5 text-[var(--success-text)]" />
              RAM
            </span>
            <span className="font-mono font-semibold tabular text-[var(--text-secondary)]">%{ramPct}</span>
          </div>
          <div className="text-[13.5px] font-mono font-semibold tabular truncate">
            {ram ? `${ram.used_gb}/${ram.total_gb}G` : "—"}
          </div>
          <div className="h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden">
            <motion.div
              initial={false}
              animate={{
                width: `${ramPct}%`,
                backgroundColor:
                  ramPct > 85 ? "var(--danger)" : ramPct > 70 ? "var(--warning)" : "var(--success)",
              }}
              transition={{ duration: 0.4, ease: EASE_OUT_EXPO }}
              className="h-full rounded-full"
            />
          </div>
        </div>

        <div className="px-3.5 py-2.5 space-y-1.5">
          <div className="flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
            <span className="flex items-center gap-1.5 font-medium">
              <Database className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              {disk?.drive || "C:"}
            </span>
            <span className="font-mono font-semibold tabular text-[var(--text-secondary)]">%{diskPct}</span>
          </div>
          <div className="text-[13.5px] font-mono font-semibold tabular truncate">
            {disk ? `${Math.round(disk.used_gb)}/${Math.round(disk.total_gb)}G` : "—"}
          </div>
          <div className="h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden">
            <motion.div
              initial={false}
              animate={{
                width: `${diskPct}%`,
                backgroundColor:
                  diskPct > 90 ? "var(--danger)" : diskPct > 80 ? "var(--warning)" : "var(--text-muted)",
              }}
              transition={{ duration: 0.4, ease: EASE_OUT_EXPO }}
              className="h-full rounded-full"
            />
          </div>
        </div>
      </div>

      <div className="px-4 py-2 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/50 flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)] mr-1">
            Servisler
          </span>
          {[
            ["llama", "llama-server", ":18081", llamaUp],
            ["agent", "Ajan API", ":18090", agentUp],
          ].map(([id, name, port, up]) => (
            <div
              key={id}
              className="h-8 inline-flex items-center gap-2 pl-2.5 pr-1 rounded-xl border border-[var(--border)] bg-[var(--bg-surface)]"
            >
              <StatusDot state={up ? "on" : "off"} className="w-2 h-2 shrink-0" />
              <span className="text-[12px] font-medium">{name}</span>
              <span className="text-[11px] font-mono tabular text-[var(--text-muted)]">{port}</span>
              <div className="flex items-center gap-0.5 ml-0.5">
                {up ? (
                  <>
                    <button
                      type="button"
                      disabled={isBusy(`svc_${id}`)}
                      onClick={() => svcAction(id, "restart")}
                      title={`${name} yeniden başlat`}
                      className="w-6 h-6 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 transition cursor-pointer"
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      disabled={isBusy(`svc_${id}`)}
                      onClick={() => svcAction(id, "stop")}
                      title={`${name} durdur`}
                      className="w-6 h-6 rounded-lg flex items-center justify-center text-[var(--danger-text)] hover:bg-[var(--danger-soft)] disabled:opacity-40 transition cursor-pointer"
                    >
                      <Square className="w-3 h-3 fill-current" />
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    disabled={isBusy(`svc_${id}`)}
                    onClick={() => svcAction(id, "start")}
                    title={`${name} başlat`}
                    className="px-2.5 h-6 rounded-lg inline-flex items-center gap-1 text-[11.5px] font-medium text-[var(--accent-text)] bg-[var(--accent-soft)] hover:brightness-110 disabled:opacity-40 transition cursor-pointer"
                  >
                    <Play className="w-3 h-3 fill-current" />
                    Başlat
                  </button>
                )}
              </div>
            </div>
          ))}
          <div className="h-8 inline-flex items-center gap-2 pl-2.5 pr-1 rounded-xl border border-[var(--border)] bg-[var(--bg-surface)]">
            <StatusDot state={strataUp ? "on" : "off"} className="w-2 h-2 shrink-0" />
            <span className="text-[12px] font-medium">Strata</span>
            <span className="text-[11px] font-mono tabular text-[var(--text-muted)]">:{strataPort}</span>
            {strataUp && (
              <span
                className={`text-[10.5px] font-mono px-1.5 py-0.5 rounded-md ${
                  strataManaged
                    ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                    : "bg-[var(--bg-hover)] text-[var(--text-muted)]"
                }`}
                title={strataManaged ? "Minus tarafından yönetiliyor" : "Harici Strata süreci çalışıyor"}
              >
                {strataManaged ? "Minus" : "Harici"}
              </span>
            )}
            <div className="flex items-center gap-0.5 ml-0.5">
              {strataUp ? (
                <>
                  <button
                    type="button"
                    disabled={isBusy("svc_strata")}
                    onClick={() => svcAction("strata", "restart")}
                    title="Strata motorunu yeniden başlat"
                    className="w-6 h-6 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 transition cursor-pointer"
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    disabled={isBusy("svc_strata")}
                    onClick={() => svcAction("strata", "stop")}
                    title="Strata motorunu durdur"
                    className="w-6 h-6 rounded-lg flex items-center justify-center text-[var(--danger-text)] hover:bg-[var(--danger-soft)] disabled:opacity-40 transition cursor-pointer"
                  >
                    <Square className="w-3 h-3 fill-current" />
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  disabled={isBusy("svc_strata")}
                  onClick={() => svcAction("strata", "start")}
                  title="Strata motorunu arka planda başlat"
                  className="px-2.5 h-6 rounded-lg inline-flex items-center gap-1 text-[11.5px] font-medium text-[var(--accent-text)] bg-[var(--accent-soft)] hover:brightness-110 disabled:opacity-40 transition cursor-pointer"
                >
                  <Play className="w-3 h-3 fill-current" />
                  Başlat
                </button>
              )}
            </div>
          </div>
        </div>

        <SegmentedControl
          value={iniRawMode ? "raw" : "form"}
          onChange={(v) => setIniRawMode(v === "raw")}
          options={[
            { value: "form", label: "Görsel Düzen" },
            { value: "raw", label: "modeller.ini" },
          ]}
        />
      </div>
    </div>
  );
}
