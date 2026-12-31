import React, { useEffect, useState } from "react";
import {
  Network,
  Database,
  Sparkles,
  Workflow,
  RefreshCw,
} from "lucide-react";
import { api } from "../../api.js";
import { StatusDot, Button } from "../ui.jsx";
import V4ProxyTab from "./V4ProxyTab.jsx";
import V4RagTab from "./V4RagTab.jsx";
import V4CreativeTab from "./V4CreativeTab.jsx";
import V4AutomationTab from "./V4AutomationTab.jsx";

const SUB_TABS = [
  { id: "proxy", label: "Proxy & Ajanlar", icon: Network },
  { id: "rag", label: "Bilgi & RAG", icon: Database },
  { id: "creative", label: "Ses & Şablonlar", icon: Sparkles },
  { id: "automation", label: "Otomasyon", icon: Workflow },
];

export default function V4HubPanel({ toast, refreshKey = 0 }) {
  const [subTab, setSubTab] = useState("proxy");
  const [refreshTick, setRefreshTick] = useState(0);
  const combinedTick = refreshTick + refreshKey;
  const [summary, setSummary] = useState({
    embedRunning: false,
    embedProvider: "auto",
    whisperRunning: false,
    ttsRunning: false,
    remoteEnabled: false,
    ragChunks: 0,
    schedCount: 0,
  });

  const notify = (msg, type = "ok") => {
    if (typeof toast === "function") toast(msg, type);
  };

  const loadSummary = async () => {
    try {
      const [ragR, audioR, remR, schedR] = await Promise.all([
        api("/api/rag/stats").catch(() => null),
        api("/api/audio/status").catch(() => null),
        api("/api/remote/config").catch(() => null),
        api("/api/scheduled-tasks").catch(() => null),
      ]);
      setSummary({
        embedRunning: !!ragR?.embed_server_running,
        embedProvider: ragR?.embed_provider || "auto",
        whisperRunning: !!audioR?.whisper_running,
        ttsRunning: !!audioR?.tts_running,
        remoteEnabled: !!(remR?.enabled ?? remR?.config?.enabled),
        ragChunks: ragR?.stats?.chunks ?? 0,
        schedCount: (schedR?.tasks || []).length,
      });
    } catch {
      /* noop */
    }
  };

  useEffect(() => {
    loadSummary();
  }, [combinedTick]);

  const cloudEmbedActive = ["auto", "gemini", "cloudflare", "cloud"].includes(summary.embedProvider);
  const statusItems = [
    { label: "Dış Bağlantı", on: true, detail: typeof window !== "undefined" && window.location.port ? `:${window.location.port}` : ":8765" },
    {
      label: "Anlam Arama",
      on: summary.embedRunning || cloudEmbedActive,
      detail: summary.embedRunning ? ":18084" : cloudEmbedActive ? `Bulut (${summary.embedProvider})` : "Kapalı",
    },
    { label: "Ses→Yazı", on: summary.whisperRunning, detail: ":18082" },
    { label: "Yazı→Ses", on: summary.ttsRunning, detail: ":18083" },
    { label: "Uzaktan", on: summary.remoteEnabled, detail: summary.remoteEnabled ? "Açık" : "Kapalı" },
  ];

  return (
    <div className="h-full min-h-0 flex flex-col gap-3">
      {/* Compact Live Status Ribbon */}
      <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] min-h-[46px] px-4 py-2 flex flex-wrap items-center justify-between gap-2.5 shrink-0">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
          {statusItems.map((it) => (
            <div key={it.label} className="inline-flex items-center gap-1.5 text-[11px]">
              <StatusDot state={it.on ? "on" : "off"} className="w-1.5 h-1.5" />
              <span className="font-medium text-[var(--text-primary)]">{it.label}</span>
              <span className="font-mono text-[10.5px] text-[var(--text-muted)]">{it.detail}</span>
            </div>
          ))}
        </div>
        <div className="flex items-center gap-3 text-[11px] font-mono text-[var(--text-muted)]">
          <span className="tabular">RAG: {summary.ragChunks} parça</span>
          <span>·</span>
          <span className="tabular">Zamanlı: {summary.schedCount}</span>
          <Button
            size="xs"
            variant="ghost"
            onClick={() => setRefreshTick((x) => x + 1)}
            title="Tüm v4 modüllerini yenile"
            className="!h-8 !w-8 !p-0 !rounded-xl"
          >
            <RefreshCw className="w-3.5 h-3.5" />
          </Button>
        </div>
      </div>

      {/* Sub-tab Navigation Bar — sıfır GPU animasyonu */}
      <div className="flex flex-wrap items-center gap-1 p-1 rounded-xl bg-[var(--bg-sidebar)] border border-[var(--border-subtle)] shrink-0">
        {SUB_TABS.map((t) => {
          const Icon = t.icon;
          const active = subTab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => setSubTab(t.id)}
              className={`flex-1 min-w-[125px] h-8 inline-flex items-center justify-center gap-1.5 px-3 rounded-lg text-[12px] font-medium transition-colors cursor-pointer border ${
                active
                  ? "bg-[var(--bg-elevated)] border-[var(--border)] text-[var(--text-primary)]"
                  : "border-transparent text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
              }`}
            >
              <Icon className="w-3.5 h-3.5 shrink-0 opacity-85" />
              <span className="truncate">{t.label}</span>
            </button>
          );
        })}
      </div>

      {/* Active Sub-tab Content */}
      <div className="flex-1 min-h-0">
        {subTab === "proxy" && (
          <V4ProxyTab toast={notify} refreshTick={combinedTick} onStatusChange={loadSummary} />
        )}
        {subTab === "rag" && (
          <V4RagTab toast={notify} refreshTick={combinedTick} onStatusChange={loadSummary} />
        )}
        {subTab === "creative" && (
          <V4CreativeTab toast={notify} refreshTick={combinedTick} onStatusChange={loadSummary} />
        )}
        {subTab === "automation" && (
          <V4AutomationTab toast={notify} refreshTick={combinedTick} onStatusChange={loadSummary} />
        )}
      </div>
    </div>
  );
}
