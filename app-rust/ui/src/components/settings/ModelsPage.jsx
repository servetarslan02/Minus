import React, { useEffect, useEffectEvent, useMemo, useState } from "react";
import { Columns2, FolderPlus, Play, RefreshCw, RotateCcw, SlidersHorizontal, Square } from "lucide-react";
import { Button, Mark } from "../ui.jsx";
import ModelBrandIcon from "../ModelBrandIcon.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { SearchInput } from "../studio/StudioPrimitives.jsx";
import { foldTr } from "../../utils/chatHelpers.js";
import { ENGINE, engineOf } from "../../utils/engines.js";
import { modelKey } from "../../utils/modelSettings.js";
import { Empty, Group, Notice, Page } from "./kit.jsx";
import { speedText, useIoGuard } from "./useIoGuard.js";
import AddModel from "./AddModel.jsx";

export const shortCtx = (n) => {
  const v = Number(n || 0);
  return !v ? "" : v >= 1048576 ? `${Math.round(v / 1048576)}M` : v >= 1024 ? `${Math.round(v / 1024)}K` : String(v);
};
export const modelTitle = (m) => m?.strata_config?.shape_title || String(m?.name || m?.id || "").replace(/^Strata\s*[—-]\s*/i, "");

/** Motorun durumu ve hangi modelin çalıştığı, tek yerden. */
export function engineState(status, modelsData) {
  const svc = status?.services?.strata || {};
  const path = (p) => String(p || "").trim().replace(/\\/g, "/").toLowerCase();
  const id = (v) => String(v || "").trim().toLowerCase();
  const livePath = path(svc.active_config_path || modelsData?.active_strata_config_path);
  const liveId = id(svc.active_model_id || modelsData?.active_strata_model_id) || (livePath ? "" : id(status?.active?.model || modelsData?.active?.model));
  const up = Boolean(svc.running);
  const starting = !up && Boolean(svc.starting);
  const isLive = (m) => {
    if (!m || (!up && !starting)) return false;
    if (livePath && path(m.strata_config?.config_path) === livePath) return true;
    if (up ? m.active_strata : m.starting_strata) return true;
    const names = [id(m.id), id(m.strata_config?.model_name)].filter(Boolean);
    return Boolean(liveId) && names.some((n) => n === liveId || n === `strata-${liveId}` || `strata-${n}` === liveId);
  };
  const live = svc.live;
  const doing = !up ? (starting ? "Yükleniyor" : "Kapalı") : live?.state === "reading" ? `Okuyor, ${Math.round(live.prefill_tok_s || 0)} token/sn` : live?.state === "generating" ? `Yazıyor, ${(live.tok_s || 0).toFixed(1)} token/sn` : svc.ready ? "Hazır" : "Bağlandı";
  return { svc, up, starting, isLive, doing, live, port: svc.port || modelsData?.strata_port || 18500, name: svc.active_model_name || svc.active_model_id || "" };
}

function Meter({ name, value, pct, detail }) {
  const p = Math.min(100, Math.max(0, Math.round(Number(pct) || 0)));
  return (
    <div className="set-meter">
      <div className="set-meter-line">
        <span>{name}</span>
        <strong>{value ?? `%${p}`}</strong>
      </div>
      <div className="set-meter-bar" data-level={p >= 92 ? "full" : p >= 80 ? "high" : undefined} role="meter" aria-label={name} aria-valuenow={p} aria-valuemin={0} aria-valuemax={100}>
        <span style={{ width: `${p}%` }} />
      </div>
      <small title={detail}>{detail}</small>
    </div>
  );
}

function Hardware({ hardware, guard }) {
  const { gpu, cpu, ram, disk } = hardware || {};
  const list = (...parts) => parts.filter(Boolean).join(", ");
  const gb = (mb) => (Number(mb || 0) / 1024).toFixed(1);
  const t = guard?.telemetry;
  const bytes = t ? (t.read_bytes_s ?? t.read_mb_s * 1048576) + (t.write_bytes_s ?? t.write_mb_s * 1048576) : 0;
  return (
    <div className="set-meters">
      {gpu && <Meter name="Ekran kartı" pct={gpu.util_pct} detail={list(gpu.temp_c !== undefined && `${Math.round(gpu.temp_c)}°C`, Number(gpu.power_w) > 0 && `${Math.round(gpu.power_w)} W`)} />}
      {gpu && <Meter name="Ekran belleği" pct={(gpu.vram_used_mb / gpu.vram_total_mb) * 100} detail={`${gb(gpu.vram_used_mb)} / ${gb(gpu.vram_total_mb)} GB`} />}
      {cpu && <Meter name="İşlemci" pct={cpu.util_pct} detail={list(cpu.temp_c != null && `${Math.round(cpu.temp_c)}°C`, cpu.power_w != null && `${Math.round(cpu.power_w)} W`)} />}
      {ram && <Meter name="RAM" pct={(ram.used_gb / ram.total_gb) * 100} detail={`${ram.used_gb} / ${ram.total_gb} GB`} />}
      {disk && <Meter name={`Disk ${disk.drive || "C:"}`} pct={(disk.used_gb / disk.total_gb) * 100} detail={`${Math.round(disk.used_gb)} / ${Math.round(disk.total_gb)} GB`} />}
      {t && <Meter name="SSD" value={speedText(bytes)} pct={(bytes / 1048576 / Math.max(1, guard.config?.max_mb_s || 800)) * 100} detail={!guard.config?.enabled ? "Koruma kapalı" : t.throttling ? "Yavaşlatılıyor" : `Sınır ${guard.config.max_mb_s} MB/sn`} />}
    </div>
  );
}

export default function ModelsPage({ status, modelsData, selectedModel, drafts, selectModel, engineAction, isBusy, toast, onPollStatus, onRefreshStatus, onReloadModels, strataUpdate, onOpenCompare, openPage }) {
  const [query, setQuery] = useState("");
  const [adding, setAdding] = useState(null);
  const { guard } = useIoGuard(toast);
  const poll = useEffectEvent(() => onPollStatus?.());
  const { checkIfStale } = strataUpdate;
  useEffect(() => checkIfStale(), [checkIfStale]);
  useEffect(() => {
    poll();
    const t = setInterval(() => !document.hidden && poll(), 1000);
    return () => clearInterval(t);
  }, []);

  const engine = engineState(status, modelsData);
  // Sıra başlatınca ya da kaydedince değişmez: hazır olanlar önce, sonra ada göre.
  const models = useMemo(() => {
    const score = (m) => (m.has_strata_config ? 2 : 0) + (m.is_complete ? 1 : 0);
    return (modelsData?.models || [])
      .filter((m) => ENGINE[engineOf(m)].ready)
      .sort((a, b) => score(b) - score(a) || modelTitle(a).localeCompare(modelTitle(b), "tr") || modelKey(a).localeCompare(modelKey(b)));
  }, [modelsData]);
  const shown = models.filter((m) => foldTr(`${modelTitle(m)} ${m.id} ${m.quant || ""}`).includes(foldTr(query.trim())));
  const running = models.find(engine.isLive);
  const busy = isBusy("engine");
  const lastLog = engine.starting && engine.svc.log_tail?.at?.(-1);
  const { live } = engine;

  return (
    <Page
      title="Modeller"
      actions={
        <>
          {(strataUpdate.hasUpdate || strataUpdate.active) && (
            <Button variant="accentSoft" onClick={strataUpdate.open}>
              <RefreshCw className={`w-3.5 h-3.5 ${strataUpdate.active ? "animate-spin" : ""}`} />
              {strataUpdate.active ? "Güncelleniyor" : "Strata güncellemesi var"}
            </Button>
          )}
          {onOpenCompare && (
            <Button data-testid="open-compare-btn" data-setting="compare" onClick={onOpenCompare}>
              <Columns2 className="w-3.5 h-3.5" /> Karşılaştır
            </Button>
          )}
        </>
      }
    >
      <section className="flex flex-col gap-6" data-setting="engine-status" aria-label="Çalışan model">
        <div className="set-engine">
          <Mark state={engine.up ? "on" : engine.starting ? "wait" : "off"} />
          <div className="min-w-0 flex-1 basis-56">
            <div className="set-engine-name truncate">{running ? modelTitle(running) : engine.up || engine.starting ? engine.name || "Model" : "Çalışan model yok"}</div>
            <div className="set-engine-state" role="status">
              {engine.doing}
              {engine.up && live?.ctx_limit > 0 && `, sohbet belleği ${Number(live.ctx_used || 0).toLocaleString("tr-TR")} / ${shortCtx(live.ctx_limit)}`}
              {engine.up && !(engine.svc.managed_by_minus ?? modelsData?.strata_managed) && ", Minus dışında başlatıldı"}
            </div>
          </div>
          <div className="set-actions">
            {engine.up && (
              <Button disabled={busy} onClick={() => engineAction("restart", running || selectedModel)}>
                <RotateCcw className="w-3.5 h-3.5" /> Yeniden başlat
              </Button>
            )}
            {(engine.up || engine.starting) && (
              <Button variant="danger" disabled={busy} onClick={() => engineAction("stop", running || selectedModel)}>
                <Square className="w-3 h-3 fill-current" /> {engine.up ? "Durdur" : "Vazgeç"}
              </Button>
            )}
          </div>
        </div>
        {lastLog && <Notice><span className="font-mono text-[12px]">{lastLog}</span></Notice>}
        <Hardware hardware={status?.hardware} guard={guard} />
      </section>

      <Group
        title="Modellerin"
        note={models.length > 0 ? `${models.length} model` : ""}
        actions={
          <>
            {models.length > 5 && <SearchInput value={query} onChange={setQuery} placeholder="Model ara" className="w-44" />}
            <Button data-setting="model-add" variant={adding ? "accentSoft" : "secondary"} aria-expanded={Boolean(adding)} onClick={() => setAdding((a) => (a ? null : { path: "" }))}>
              <FolderPlus className="w-3.5 h-3.5" /> Model ekle
            </Button>
          </>
        }
      >
        {adding && (
          <AddModel
            key={adding.path}
            startPath={adding.path}
            port={engine.port}
            toast={toast}
            onClose={() => setAdding(null)}
            onAdded={async () => {
              setAdding(null);
              await onReloadModels?.();
              onRefreshStatus?.();
            }}
          />
        )}
        <div className="set-items" data-setting="model-list">
          {shown.map((m) => {
            const key = modelKey(m);
            const isLive = engine.isLive(m);
            const cfg = m.strata_config;
            const unsaved = Boolean(drafts[key]);
            const name = modelTitle(m);
            return (
              <div key={key} className="set-item" data-active={key === modelKey(selectedModel) || undefined}>
                <Mark state={isLive ? (engine.up ? "on" : "wait") : "off"} label={isLive ? engine.doing : "Kapalı"} />
                <ModelBrandIcon name={name} size={18} />
                <button
                  type="button"
                  className="set-item-main"
                  onClick={() => {
                    selectModel(m);
                    openPage("answers");
                  }}
                >
                  <span className="set-item-line">
                    <span className="truncate font-medium">{name}</span>
                    {unsaved && <span className="set-tag" data-tone="warn">Kaydedilmedi</span>}
                  </span>
                  <span className="set-item-desc">
                    {[m.quant, `${m.size_gb} GB`, cfg && `${shortCtx(cfg.max_context)} bağlam`, cfg?.model_name && foldTr(cfg.model_name) !== foldTr(name) && cfg.model_name].filter(Boolean).join(", ")}
                  </span>
                </button>
                <span className="set-item-tail">
                  {!m.has_strata_config ? (
                    <Button onClick={() => setAdding({ path: m.path || "" })}>Kurulumu tamamla</Button>
                  ) : isLive ? (
                    <span className="set-item-meta pr-2">{engine.up ? "Çalışıyor" : "Yükleniyor"}</span>
                  ) : (
                    <Button
                      disabled={busy || engine.starting}
                      onClick={() => {
                        selectModel(m);
                        engineAction(engine.up ? "restart" : "start", m);
                      }}
                    >
                      <Play className="w-3 h-3 fill-current" /> {engine.up ? "Buna geç" : "Başlat"}
                    </Button>
                  )}
                  <PanelButton
                    icon={SlidersHorizontal}
                    label={`${name} ayarları`}
                    onClick={() => {
                      selectModel(m);
                      openPage("answers");
                    }}
                  />
                </span>
              </div>
            );
          })}
        </div>
        {modelsData && shown.length === 0 && (
          <Empty title={models.length ? `"${query}" adında model yok` : "Henüz model yok"} desc={models.length ? "" : "Model klasörünü göster; Minus dosyaları tanıyıp hazırlar. Dosyaların yerinde kalır."} action={!models.length && !adding && <Button variant="primary" onClick={() => setAdding({ path: "" })}>Model ekle</Button>} />
        )}
      </Group>
    </Page>
  );
}
