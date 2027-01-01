import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useMemo, useState } from "react";
import { api } from "../../api.js";
import { Button } from "../ui.jsx";
import { Empty, ListItem, More, Output, Page, Split } from "../settings/kit.jsx";
import { SearchInput } from "./StudioPrimitives.jsx";
import SystemHistorySubTab from "./SystemHistorySubTab.jsx";

const QUICK_CMDS = [
  {
    label: "En çok RAM kullananlar",
    cmd: "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 8 Name, @{N='MB';E={[math]::Round($_.WorkingSet64/1MB,1)}}",
  },
  {
    label: "Minus'un portları",
    cmd: "Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalPort -in 18080,18081,18082,18083,18084,18090,18500,47831 } | Select-Object LocalPort, OwningProcess",
  },
  {
    label: "Disk doluluğu",
    cmd: "Get-PSDrive -PSProvider FileSystem | Select-Object Name, @{N='UsedGB';E={[math]::Round($_.Used/1GB,1)}}, @{N='FreeGB';E={[math]::Round($_.Free/1GB,1)}}",
  },
];

function formatSize(bytes) {
  const b = Number(bytes || 0);
  if (b >= 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(2)} MB`;
  return b < 1024 ? `${b} bayt` : `${Math.round(b / 1024)} KB`;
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
  isBusy,
  page,
}) {
  const [fileHist, setFileHist] = useState([]);
  const [snapshotCount, setSnapshotCount] = useState(0);
  // Her kart kendi iletisini gösterir; biri ötekini silmez.
  const [said, setSaid] = useState({});
  const [backupsTaken, setBackupsTaken] = useState(0);
  const setHistMsg = (at, text) => setSaid((p) => ({ ...p, [at]: text }));
  const [cacheStats, setCacheStats] = useState(null);

  const loadCacheStats = async () => {
    try {
      const r = await api("/api/tools/cache/stats");
      setCacheStats(r);
    } catch (e) {
      setHistMsg("cache", `Önbellek istatistikleri yüklenemedi: ${e?.message || "Ağ hatası"}`);
    }
  };

  const clearToolCache = async () => {
    const ok = await confirmAction({
      title: "Önbelleği Temizle",
      description: "Tüm araç önbelleğini temizlemek istediğinize emin misiniz?",
      confirmText: "Temizle",
      tone: "danger",
    });
    if (!ok) return;
    try {
      const r = await api("/api/tools/cache/clear", { method: "POST", body: "{}" });
      setHistMsg("cache", r.ok ? `Araç önbelleği temizlendi (${r.removed ?? 0} kayıt silindi).` : r.error || "Hata");
      loadCacheStats();
    } catch (e) {
      setHistMsg("cache", `Hata: ${e.message}`);
    }
  };

  const loadFileHist = async () => {
    try {
      const r = await api("/api/file-history");
      setFileHist(r.items || []);
      setSnapshotCount(r.snapshot_count ?? 0);
    } catch (e) {
      setHistMsg("history", `Dosya geçmişi yüklenemedi: ${e?.message || "Ağ hatası"}`);
    }
  };

  useEffect(() => {
    if (page !== "maintenance") return;
    loadFileHist();
    loadCacheStats();
  }, [page]);

  const undoFile = async (path) => {
    const ok = await confirmAction({
      title: "Dosyayı Geri Al",
      description: `'${path}' dosyasını önceki anlık görüntüye geri almak istediğinize emin misiniz?`,
      confirmText: "Geri Al",
      tone: "danger",
    });
    if (!ok) return;
    try {
      const r = await api("/api/file-history/undo", {
        method: "POST",
        body: JSON.stringify({ path }),
      });
      setHistMsg("history", r.ok ? `Geri alındı: ${path}` : r.error || "Hata");
      loadFileHist();
    } catch (e) {
      setHistMsg("history", `Hata: ${e.message}`);
    }
  };

  const backupAll = async () => {
    setHistMsg("backups", "Yedek alınıyor");
    try {
      const r = await api("/api/maintenance/backup-all", { method: "POST", timeoutMs: 0, body: "{}" });
      setHistMsg("backups", 
        r.ok
          ? `Yedek alındı: ${r.files_copied} dosya, ${formatSize(r.total_bytes)}. Yeri: ${r.backup_dir}${r.old_backups_removed ? `. ${r.old_backups_removed} eski yedek silindi.` : ""}`
          : r.error || "Hata"
      );
    } catch (e) {
      setHistMsg("backups", `Hata: ${e.message}`);
    } finally {
      setBackupsTaken((n) => n + 1);
    }
  };

  const runAutoClean = async () => {
    setHistMsg("care", "Temizleniyor");
    try {
      const r = await api("/api/maintenance/auto-clean", { method: "POST", timeoutMs: 0, body: "{}" });
      setHistMsg("care", 
        r.ok
          ? `Temizlendi: ${r.temp_files_removed} geçici dosya, ${r.cdp_cache_mb_freed} MB tarayıcı önbelleği, ${r.logs_archived} kayıt arşivi, ${r.wal_checkpointed} veritabanı`
          : r.error || "Hata"
      );
    } catch (e) {
      setHistMsg("care", `Hata: ${e.message}`);
    }
  };

  const scanRetention = async () => {
    setHistMsg("care", "15 günden eski sohbetler aranıyor");
    try {
      const r = await api("/api/sessions/retention", {
        method: "POST",
        body: JSON.stringify({ max_age_days: 15, dry_run: true }),
      });
      const names = (r.targets || []).slice(0, 5).map((t) => t.title || "Adsız sohbet").join(", ");
      setHistMsg("care", !r.ok ? r.error || "Sohbetler taranamadı." : r.sessions ? `15 günden eski ${r.sessions} sohbet var${names ? `: ${names}${r.sessions > 5 ? " ve ötekiler" : ""}` : ""}. Hiçbiri silinmedi.` : "15 günden eski sohbet yok.");
    } catch (e) {
      setHistMsg("care", `Hata: ${e.message}`);
    }
  };

  const sortedLogs = useMemo(
    () => [...logs].sort((a, b) => (b.size || 0) - (a.size || 0)),
    [logs]
  );

  if (page === "console") {
    return (
      <Page
        desc="PowerShell komutları bu bilgisayarda çalışır. Tehlikeli komutlar durdurulur."
      >
        <div className="flex gap-2" data-setting="console">
          <input
            value={psCmd}
            aria-label="PowerShell komutu"
            onChange={(e) => setPsCmd(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && !isBusy("ps") && psCmd?.trim()) runPs(); }}
            placeholder="Komut yaz"
            className="ui-input !h-9 min-w-0 flex-1 font-mono !text-[12.5px]"
          />
          <Button variant="primary" className="!h-9" disabled={isBusy("ps") || !psCmd?.trim()} onClick={runPs}>{isBusy("ps") ? "Çalışıyor" : "Çalıştır"}</Button>
        </div>
        <div className="flex flex-wrap items-center gap-1">
          <span className="set-note pr-1">Hazır komutlar</span>
          {QUICK_CMDS.map((q) => <Button key={q.label} variant="ghost" onClick={() => setPsCmd(q.cmd)}>{q.label}</Button>)}
        </div>
        <Output text={psOut} placeholder="Çıktı burada görünür." className="flex-1" />
      </Page>
    );
  }
  if (page === "logs") {
    return (
      <Page desc="Minus'un kendi kayıt dosyaları. Bir sorun olduğunda önce buraya bak.">
        <div className="contents" data-setting="logs">
          <Split
            list={logs.length === 0 ? <Empty title="Kayıt dosyası yok" /> : <More items={sortedLogs} first={60} step={100} noun="dosya" render={(l) => <ListItem key={l.name} active={logName === l.name} title={l.name} meta={formatSize(l.size)} onClick={() => openLog(l.name)} />} />}
          >
            {logName ? (
              <>
                <div className="set-split-bar">
                  <form className="flex flex-1 gap-2" onSubmit={(e) => { e.preventDefault(); openLog(logName); }}>
                    <SearchInput value={logQ} onChange={setLogQ} placeholder="Bu dosyada ara" className="flex-1" />
                    <Button type="submit" disabled={isBusy("openLog")}>Ara</Button>
                  </form>
                </div>
                <Output text={logContent} placeholder="Yükleniyor" label={logName} className="set-output-flat flex-1" />
              </>
            ) : (
              <Empty title="Bir dosya seç" desc="Son 250 satırı gösterilir." />
            )}
          </Split>
        </div>
      </Page>
    );
  }
  return (
    <SystemHistorySubTab fileHist={fileHist} snapshotCount={snapshotCount} said={said} backupsTaken={backupsTaken} cacheStats={cacheStats} scanRetention={scanRetention} loadFileHist={loadFileHist} runAutoClean={runAutoClean} backupAll={backupAll} loadCacheStats={loadCacheStats} clearToolCache={clearToolCache} undoFile={undoFile} runQuickAction={runQuickAction} quickOut={psOut} isBusy={isBusy} />
  );
}
