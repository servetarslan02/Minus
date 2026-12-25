import SystemHooksSubTab from "./SystemHooksSubTab.jsx";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import {
  Check,
  Code2,
  Copy,
  FileText,
  FolderArchive,
  Play,
  RotateCcw,
  Search,
  ShieldCheck,
  Terminal,
  Trash2,
  Undo2,
} from "lucide-react";
import { api } from "../../api.js";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { EmptyState } from "./StudioPrimitives.jsx";
import SystemHistorySubTab from "./SystemHistorySubTab.jsx";

const QUICK_CMDS = [
  {
    label: "En Çok RAM",
    cmd: "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 8 Name, @{N='MB';E={[math]::Round($_.WorkingSet64/1MB,1)}}",
  },
  {
    label: "Minus Portları",
    cmd: "Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalPort -in 18080,18081,18082,18083,18084,18090,47831 } | Select-Object LocalPort, OwningProcess",
  },
  {
    label: "Disk Durumu",
    cmd: "Get-PSDrive -PSProvider FileSystem | Select-Object Name, @{N='UsedGB';E={[math]::Round($_.Used/1GB,1)}}, @{N='FreeGB';E={[math]::Round($_.Free/1GB,1)}}",
  },
];

function formatSize(bytes) {
  const b = Number(bytes || 0);
  if (b >= 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(2)} MB`;
  return `${(b / 1024).toFixed(1)} KB`;
}

export default function SystemTab({
  psCmd,
  setPsCmd,
  psOut,
  runPs,
  runQuickAction,
  logs,
  logName,
  logQ,
  setLogQ,
  logContent,
  openLog,
  hooks,
  hookName,
  hookContent,
  openHook,
  isBusy,
}) {
  const [sysSub, setSysSub] = useState("console");
  const [copiedKey, setCopiedKey] = useState(null);
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);
  const [fileHist, setFileHist] = useState([]);
  const [snapshotCount, setSnapshotCount] = useState(0);
  const [histMsg, setHistMsg] = useState("");
  const [cacheStats, setCacheStats] = useState(null);

  const loadCacheStats = async () => {
    try {
      const r = await api("/api/tools/cache/stats");
      setCacheStats(r);
    } catch {}
  };

  const clearToolCache = async () => {
    try {
      const r = await api("/api/tools/cache/clear", { method: "POST", body: "{}" });
      setHistMsg(r.ok ? `Araç önbelleği temizlendi (${r.removed ?? 0} kayıt silindi).` : r.error || "Hata");
      loadCacheStats();
    } catch (e) {
      setHistMsg(`Hata: ${e.message}`);
    }
  };

  const loadFileHist = async () => {
    try {
      const r = await api("/api/file-history");
      setFileHist(r.items || []);
      setSnapshotCount(r.snapshot_count ?? 0);
    } catch {}
  };

  useEffect(() => {
    if (sysSub !== "history" || document.hidden) return;
    loadFileHist();
    loadCacheStats();
  }, [sysSub]);

  const undoFile = async (path) => {
    try {
      const r = await api("/api/file-history/undo", {
        method: "POST",
        body: JSON.stringify({ path }),
      });
      setHistMsg(r.ok ? `Geri alındı: ${path}` : r.error || "Hata");
      loadFileHist();
    } catch (e) {
      setHistMsg(`Hata: ${e.message}`);
    }
  };

  const backupAll = async () => {
    setHistMsg("Tam yedek (zstd sıkıştırılmış) alınıyor…");
    try {
      const r = await api("/api/maintenance/backup-all", { method: "POST", body: "{}" });
      setHistMsg(
        r.ok
          ? `Tam yedek alındı (${r.files_copied} dosya, zstd: ${Math.round((r.total_bytes || 0) / 1024)} KB, silinen eski: ${r.old_backups_removed ?? 0}): ${r.backup_dir}`
          : r.error || "Hata"
      );
    } catch (e) {
      setHistMsg(`Hata: ${e.message}`);
    }
  };

  const runAutoClean = async () => {
    setHistMsg("Oto bakım ve temizlik çalışıyor…");
    try {
      const r = await api("/api/maintenance/auto-clean", { method: "POST", body: "{}" });
      setHistMsg(
        r.ok
          ? `Bakım tamam: geçici dosya=${r.temp_files_removed}, cdp_cache=${r.cdp_cache_mb_freed} MB, log_arsiv=${r.logs_archived}, wal=${r.wal_checkpointed}`
          : r.error || "Hata"
      );
    } catch (e) {
      setHistMsg(`Hata: ${e.message}`);
    }
  };

  const scanRetention = async () => {
    setHistMsg("15 günden eski oturumlar taranıyor…");
    try {
      const r = await api("/api/sessions/retention", {
        method: "POST",
        body: JSON.stringify({ max_age_days: 15, dry_run: true }),
      });
      setHistMsg(`Oturum tarama (dry-run): ${JSON.stringify(r)}`);
    } catch (e) {
      setHistMsg(`Hata: ${e.message}`);
    }
  };

  const previewCompact = async () => {
    setHistMsg("Sıkıştırma önizlemesi hesaplanıyor…");
    try {
      const r = await api("/api/sessions/compact-preview", {
        method: "POST",
        body: JSON.stringify({
          messages: [{ role: "user", content: "Örnek sohbet bağlam sıkıştırma önizleme kontrolü." }],
          max_chars: 400,
        }),
      });
      setHistMsg(
        r.ok
          ? `Önizleme (${r.source}, ~${r.estimated_tokens} tok): ${r.summary || ""}`
          : r.error || JSON.stringify(r)
      );
    } catch (e) {
      setHistMsg(`Hata: ${e.message}`);
    }
  };

  const sortedLogs = useMemo(
    () => [...logs].sort((a, b) => (b.size || 0) - (a.size || 0)),
    [logs]
  );

  const copyText = (key, text) => {
    try {
      navigator.clipboard?.writeText(text || "")?.catch?.(() => {});
      setCopiedKey(key);
      clearTimeout(copyTimerRef.current);
      copyTimerRef.current = setTimeout(() => setCopiedKey((prev) => (prev === key ? null : prev)), 1400);
    } catch {}
  };

  const countLines = (text) => (text ? text.split("\n").length : 0);

  const triggerQuickAction = (kind) => {
    if (kind === "health" || kind === "clean-images" || kind === "clean-screen") {
      setSysSub("console");
    }
    runQuickAction(kind);
  };

  return (
    <div className="h-full min-h-0 flex flex-col gap-3">
      {/* Sub-navigation + Maintenance Actions */}
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <SegmentedControl
          value={sysSub}
          onChange={setSysSub}
          options={[
            { value: "console", label: "Konsol & Bakım" },
            { value: "logs", label: `Sistem Logları (${logs.length})` },
            { value: "hooks", label: `Hook İnceleyici (${hooks.length})` },
            { value: "history", label: `Dosya Geçmişi (${fileHist.length})` },
          ]}
        />
        <div className="flex flex-wrap items-center gap-1.5">
          <Button
            size="xs"
            variant="secondary"
            disabled={isBusy("qa_health")}
            onClick={() => triggerQuickAction("health")}
          >
            <ShieldCheck className="w-3 h-3 text-[var(--success-text)]" />
            Sağlık Kontrolü
          </Button>
          <Button
            size="xs"
            variant="secondary"
            disabled={isBusy("qa_rotate")}
            onClick={() => triggerQuickAction("rotate")}
          >
            <RotateCcw className="w-3 h-3 text-[var(--info-text)]" />
            Log Rotasyonu
          </Button>
          <Button
            size="xs"
            variant="secondary"
            disabled={isBusy("qa_clean-images")}
            onClick={() => triggerQuickAction("clean-images")}
          >
            <Trash2 className="w-3 h-3 text-[var(--warning-text)]" />
            Görsel Temizle
          </Button>
          <Button
            size="xs"
            variant="primary"
            onClick={() => {
              setSysSub("history");
              backupAll();
            }}
          >
            <FolderArchive className="w-3 h-3" />
            Tam Yedek Al
          </Button>
        </div>
      </div>

      {sysSub === "history" && (
        <SystemHistorySubTab
          fileHist={fileHist}
          snapshotCount={snapshotCount}
          histMsg={histMsg}
          cacheStats={cacheStats}
          scanRetention={scanRetention}
          previewCompact={previewCompact}
          loadFileHist={loadFileHist}
          runAutoClean={runAutoClean}
          backupAll={backupAll}
          loadCacheStats={loadCacheStats}
          clearToolCache={clearToolCache}
          undoFile={undoFile}
        />
      )}

      {/* View 1: PowerShell Terminal */}
      {sysSub === "console" && (
        <div className="flex-1 min-h-0 flex flex-col rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
          <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/50 flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <span className="w-2 h-2 rounded-full bg-[var(--success)]" />
              <Terminal className="w-3.5 h-3.5 text-[var(--accent-text)]" />
              <span className="text-xs font-semibold text-[var(--text-primary)]">
                PowerShell Konsolu
              </span>
              <Badge tone="neutral">Guard Korumalı</Badge>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              {QUICK_CMDS.map((q) => (
                <button
                  key={q.label}
                  type="button"
                  onClick={() => setPsCmd(q.cmd)}
                  className="px-2.5 py-1 rounded-lg text-[10.5px] font-medium bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--accent-border)] transition cursor-pointer"
                >
                  {q.label}
                </button>
              ))}
              {psOut && (
                <Button
                  size="xs"
                  variant="secondary"
                  onClick={() => copyText("ps", psOut)}
                >
                  {copiedKey === "ps" ? (
                    <Check className="w-3 h-3 text-[var(--success-text)]" />
                  ) : (
                    <Copy className="w-3 h-3" />
                  )}
                  {copiedKey === "ps" ? "Kopyalandı" : "Çıktıyı Kopyala"}
                </Button>
              )}
            </div>
          </div>

          <div className="p-3.5 flex-1 min-h-0 flex flex-col gap-3">
            <div className="flex items-center gap-2 rounded-xl border border-[var(--border)] bg-[var(--bg-code)] px-3 py-1.5 focus-within:border-[var(--accent-border)] transition">
              <span className="font-mono text-xs font-semibold text-[var(--accent-text)] select-none shrink-0">
                PS&gt;
              </span>
              <input
                value={psCmd}
                onChange={(e) => setPsCmd(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("ps") && psCmd?.trim()) runPs(); }}
                placeholder="PowerShell komutu yaz veya yukarıdan hazır komut seç…"
                className="flex-1 bg-transparent font-mono text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none py-1"
              />
              <Button size="sm" variant="primary" disabled={isBusy("ps")} onClick={runPs}>
                <Play className="w-3.5 h-3.5 fill-current" />
                {isBusy("ps") ? "Çalışıyor…" : "Çalıştır"}
              </Button>
            </div>

            <div className="flex-1 min-h-0 flex flex-col rounded-xl border border-[var(--border)] bg-[var(--bg-code)] overflow-hidden">
              <pre className="flex-1 min-h-0 font-mono text-[12px] leading-relaxed p-4 overflow-y-auto whitespace-pre-wrap break-words text-[var(--text-primary)]">
                {psOut ||
                  "PowerShell çıktısı burada görünür. Yukarıdaki hazır komutları veya bakım işlemlerini tek tıkla çalıştırabilirsin."}
              </pre>
              <div className="px-4 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)]">
                <span>stdout / stderr</span>
                <span>{countLines(psOut)} satır</span>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* View 2: Unified Framed Split-Pane Log Viewer */}
      {sysSub === "logs" && (
        <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 lg:grid-cols-12">
          {/* Log File Sidebar */}
          <div className="lg:col-span-4 min-h-0 border-b lg:border-b-0 lg:border-r border-[var(--border-subtle)] bg-[var(--bg-canvas)]/30 flex flex-col">
            <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] flex items-center justify-between shrink-0">
              <span className="text-[11px] font-semibold text-[var(--text-secondary)]">
                Log Dosyaları
              </span>
              <span className="text-[10px] font-mono text-[var(--text-muted)]">
                boyuta göre
              </span>
            </div>
            <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1">
              {sortedLogs.length === 0 ? (
                <EmptyState icon={FileText} title="Log dosyası yok" />
              ) : (
                sortedLogs.map((l) => {
                  const active = logName === l.name;
                  return (
                    <button
                      key={l.name}
                      type="button"
                      onClick={() => openLog(l.name)}
                      className={`relative w-full text-left px-3 py-2.5 rounded-xl transition cursor-pointer flex items-center justify-between gap-2 ${
                        active
                          ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      {active && (
                        <span className="absolute left-0 top-2 bottom-2 w-0.5 rounded-r bg-[var(--accent)]" />
                      )}
                      <div className="min-w-0 flex items-center gap-2">
                        <FileText className="w-3.5 h-3.5 shrink-0 opacity-75" />
                        <span className="font-mono text-xs font-medium truncate">{l.name}</span>
                      </div>
                      <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                        {formatSize(l.size)}
                      </span>
                    </button>
                  );
                })
              )}
            </div>
          </div>

          {/* Log Content Viewer */}
          <div className="lg:col-span-8 flex flex-col min-h-0">
            <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex flex-wrap items-center gap-2">
              <input
                value={logQ}
                onChange={(e) => setLogQ(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && logName && openLog(logName)}
                placeholder="Log içinde anahtar kelime filtrele…"
                className="flex-1 min-w-[180px] ui-input font-mono text-xs"
              />
              <Button
                size="xs"
                variant="secondary"
                disabled={!logName || isBusy("openLog")}
                onClick={() => logName && openLog(logName)}
              >
                <Search className="w-3 h-3" />
                Filtrele
              </Button>
              <Button
                size="xs"
                variant="secondary"
                disabled={!logContent}
                onClick={() => copyText("log", logContent)}
              >
                {copiedKey === "log" ? (
                  <Check className="w-3 h-3 text-[var(--success-text)]" />
                ) : (
                  <Copy className="w-3 h-3" />
                )}
              </Button>
            </div>
            <pre className="flex-1 min-h-0 font-mono text-[11.5px] leading-relaxed bg-[var(--bg-code)]/65 p-4 overflow-y-auto whitespace-pre-wrap break-words text-[var(--text-primary)]">
              {logContent || "Sol taraftan incelemek istediğin log dosyasını seç."}
            </pre>
            <div className="px-4 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)] shrink-0">
              <span className="truncate">{logName || "Seçili dosya yok"}</span>
              <span>{countLines(logContent)} satır</span>
            </div>
          </div>
        </div>
      )}

      {/* View 3: Unified Framed Split-Pane Hook Inspector */}
      {sysSub === "hooks" && (
        <SystemHooksSubTab
          hooks={hooks} hookName={hookName} hookContent={hookContent} openHook={openHook}
          copyText={copyText} copiedKey={copiedKey} countLines={countLines}
          formatSize={formatSize} isBusy={isBusy} triggerQuickAction={triggerQuickAction}
        />
      )}
    </div>
  );
}
