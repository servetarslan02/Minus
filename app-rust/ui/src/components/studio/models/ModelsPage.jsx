import React, { useEffect, useMemo, useState } from "react";
import { Box, Columns2, Play, Plus, RefreshCw, RotateCcw, SlidersHorizontal, Square } from "lucide-react";
import { Popover } from "radix-ui";
import { Button } from "../../common/ui.jsx";
import ModelBrandIcon from "../../common/ModelBrandIcon.jsx";
import { StrataUpdateBody } from "../../status/StrataUpdatePanel.jsx";
import { EmptyState, IconButton, Nothing, PageActions, Row, SearchInput, Section, Tag } from "../common/StudioPrimitives.jsx";
import ModelAddPanel from "./ModelAddPanel.jsx";
import { useIoGuard } from "../../../hooks/engine/useIoGuard.js";
import { useModelEngine } from "../../../hooks/engine/useModelEngine.js";
import { foldTr } from "../../../utils/chat/chatHelpers.js";
import { canStart, shortCtx } from "../../../utils/engine/engineState.js";
import { engineOf } from "../../../utils/engine/engines.js";
import { fmtSpeed } from "../../../utils/files/modelFiles.js";
import { modelKey } from "../../../utils/engine/modelSettings.js";
import { modelTitle } from "../../../utils/engine/pickModels.js";

const pctOf = (used, total) => (total > 0 ? Math.min(100, Math.max(0, Math.round((used / total) * 100))) : 0);
const num = (v) => Number(v) || 0;

function Gauge({ label, value, note, pct, warn = 75, bad = 90, title }) {
  return (
    <div title={title}>
      <span>{label}</span>
      <b>{value}</b>
      <div className="st-bar"><i data-tone={pct >= bad ? "bad" : pct >= warn ? "warn" : undefined} style={{ width: `${pct}%` }} /></div>
      <small>{note || "\u00a0"}</small>
    </div>
  );
}

function Gauges({ hw, io }) {
  const { gpu, cpu, ram, disk } = hw || {};
  const heat = (x) => [x?.temp_c != null && `${Math.round(x.temp_c)}°C`, num(x?.power_w) > 0 && `${Math.round(x.power_w)} W`].filter(Boolean).join(", ");
  const gb = (n) => num(n).toLocaleString("tr-TR", { maximumFractionDigits: 1 });
  const vram = pctOf(num(gpu?.vram_used_mb), num(gpu?.vram_total_mb));
  const t = io?.telemetry;
  const speed = (kind) => t?.[`${kind}_bytes_s`] ?? Math.round(num(t?.[`${kind}_mb_s`]) * 1048576);
  const limit = Math.max(1, num(io?.config?.max_mb_s) || 800);
  return (
    <div className="st-gauges">
      <Gauge label="Ekran kartı" value={`%${Math.round(num(gpu?.util_pct))}`} note={heat(gpu)} pct={Math.min(100, num(gpu?.util_pct))} warn={101} bad={101} title={[gpu?.name, gpu?.clock_mhz && `${Math.round(gpu.clock_mhz)} MHz`].filter(Boolean).join(", ")} />
      <Gauge label="Ekran belleği" value={`%${vram}`} note={gpu ? `${gb(gpu.vram_used_mb / 1024)} / ${gb(gpu.vram_total_mb / 1024)} GB` : ""} pct={vram} />
      <Gauge label="İşlemci" value={`%${Math.round(num(cpu?.util_pct))}`} note={heat(cpu)} pct={Math.min(100, num(cpu?.util_pct))} />
      <Gauge label="RAM" value={`%${pctOf(num(ram?.used_gb), num(ram?.total_gb))}`} note={ram ? `${gb(ram.used_gb)} / ${gb(ram.total_gb)} GB` : ""} pct={pctOf(num(ram?.used_gb), num(ram?.total_gb))} />
      <Gauge label={`Disk ${disk?.drive || "C:"}`} value={`%${pctOf(num(disk?.used_gb), num(disk?.total_gb))}`} note={disk?.total_gb ? `${Math.round(disk.used_gb)} / ${Math.round(disk.total_gb)} GB` : ""} pct={pctOf(num(disk?.used_gb), num(disk?.total_gb))} warn={85} bad={95} />
      <Gauge label="SSD okuma" value={fmtSpeed(speed("read"))} note={`Yazma ${fmtSpeed(speed("write"))}`} pct={Math.min(100, Math.round(((num(t?.read_mb_s) + num(t?.write_mb_s)) / limit) * 100))} warn={t?.throttling ? 0 : 101} bad={101} title={io?.config?.enabled ? `Isınma koruması açık, sınır ${limit} MB/sn` : "Isınma koruması kapalı"} />
    </div>
  );
}

export default function ModelsPage(props) {
  const { place, go, status, modelsData, selectedModel, drafts, selectModel, engineAction, isBusy, toast, onRefreshStatus, onReloadModels, onOpenCompare, strataUpdate } = props;
  const [adding, setAdding] = useState(() => (place.item === "model-add" ? { path: place.extra || "" } : null));
  const [query, setQuery] = useState("");
  const { guard } = useIoGuard(toast);
  const { models, engine, runningModel, startable, isRunning, isStarting } = useModelEngine(props);
  const { checkIfStale } = strataUpdate;
  useEffect(() => checkIfStale(), [checkIfStale]);

  const shown = useMemo(() => {
    const words = foldTr(query).split(/\s+/).filter(Boolean);
    return models.filter((m) => {
      const hay = foldTr(`${modelTitle(m)} ${m.name || ""} ${m.id || ""} ${m.quant || ""} ${m.strata_config?.model_name || ""}`);
      return words.every((w) => hay.includes(w));
    });
  }, [models, query]);

  const busy = isBusy("engine");
  const current = runningModel || selectedModel;
  const on = engine.up || engine.starting;
  const live = engine.up ? engine.live : null;
  const managed = Boolean(engine.svc.managed_by_minus ?? modelsData?.strata_managed);
  const engineNote = engine.starting
    ? engine.svc.log_tail?.at?.(-1) || "Model belleğe alınıyor."
    : engine.up
      ? [engine.kind === "llama" ? "llama.cpp" : managed ? "Strata" : "Strata, Minus dışında başlatılmış", `kapı ${engine.port}`, live?.ctx_limit > 0 && `context ${num(live.ctx_used).toLocaleString("tr-TR")} / ${shortCtx(live.ctx_limit)}`].filter(Boolean).join(", ")
      : selectedModel
        ? startable ? "Başlatmaya hazır." : "Bu model henüz başlatılamıyor; profili ya da dosyası eksik."
        : "Listeden bir model seç.";

  return (
    <>
      <PageActions>
        {onOpenCompare && (
          <Button variant="secondary" size="md" onClick={onOpenCompare} data-setting="compare" data-testid="open-compare-btn" title="İki modeli yan yana dene">
            <Columns2 className="w-4 h-4" /> Karşılaştır
          </Button>
        )}
        <Button variant="secondary" size="md" aria-expanded={Boolean(adding)} onClick={() => setAdding((v) => (v ? null : { path: "" }))}>
          <Plus className="w-4 h-4" /> Model ekle
        </Button>
      </PageActions>

      <Section>
        <div className="st-engine" data-setting="engine-status" role="status">
          <div>
            <Tag tone={engine.up ? "on" : engine.starting ? "warn" : "off"}>{engine.up ? engine.doing : engine.starting ? "Yükleniyor" : "Motor kapalı"}</Tag>
            <strong>{on ? (runningModel ? modelTitle(runningModel) : engine.name) : selectedModel ? modelTitle(selectedModel) : "Model seçilmedi"}</strong>
            <small>{engineNote}</small>
          </div>
          <div className="st-acts">
            <span data-setting="engine-update" className="inline-flex">
              {strataUpdate.hasUpdate || strataUpdate.active ? (
                <Popover.Root>
                  <Popover.Trigger asChild>
                    <Button size="md" variant="accentSoft">
                      <RefreshCw className={`w-4 h-4 ${strataUpdate.active ? "animate-spin" : ""}`} />
                      {strataUpdate.active ? "Güncelleniyor…" : "Güncelleme var"}
                    </Button>
                  </Popover.Trigger>
                  <Popover.Portal>
                    <Popover.Content side="bottom" align="end" sideOffset={8} collisionPadding={10} aria-label="Strata güncellemesi" className="upd-pop">
                      <StrataUpdateBody strata={strataUpdate} modelUp={engine.up} onStartModel={() => engineAction("start", selectedModel)} />
                    </Popover.Content>
                  </Popover.Portal>
                </Popover.Root>
              ) : (
                <Button size="md" variant="ghost" disabled={strataUpdate.checking} title="Strata güncellemesi ara" onClick={() => strataUpdate.check(true)}>
                  <RefreshCw className={`w-4 h-4 ${strataUpdate.checking ? "animate-spin" : ""}`} />
                  {strataUpdate.checking ? "Aranıyor…" : strataUpdate.info ? "Strata güncel" : "Güncelleme ara"}
                </Button>
              )}
            </span>
            {engine.up && (
              <Button size="md" variant="secondary" disabled={busy} onClick={() => engineAction("restart", current)}>
                <RotateCcw className="w-4 h-4" /> Yeniden başlat
              </Button>
            )}
            {on ? (
              <Button size="md" variant="danger" disabled={busy} onClick={() => engineAction("stop", current)}>
                <Square className="w-3.5 h-3.5 fill-current" /> {engine.up ? "Durdur" : "İptal et"}
              </Button>
            ) : (
              <Button size="md" variant="primary" disabled={busy || !startable} onClick={() => engineAction("start", selectedModel)}>
                <Play className="w-4 h-4 fill-current" /> Başlat
              </Button>
            )}
          </div>
        </div>
      </Section>

      <Gauges hw={status?.hardware} io={guard} />

      {adding && <ModelAddPanel key={adding.path} startPath={adding.path} port={modelsData?.strata_port} toast={toast} onClose={() => setAdding(null)} onAdded={async () => { await onReloadModels?.(); onRefreshStatus?.(); }} />}

      <Section
        title="Modellerin"
        count={models.length}
        data-setting="model-list"
        right={models.length > 6 && <SearchInput value={query} onChange={setQuery} placeholder="Model ara" className="w-52" />}
      >
        {!models.length ? (
          <EmptyState icon={Box} title="Henüz model yok" desc="Model klasörünü göster; dosyalar yerinde kalır." action={<Button variant="primary" size="md" onClick={() => setAdding({ path: "" })}>Model ekle</Button>} />
        ) : !shown.length ? (
          <Nothing>“{query}” ile eşleşen model yok.</Nothing>
        ) : (
          <div className="st-list st-pick">
            {shown.map((m) => {
              const isLlama = engineOf(m) === "llama";
              const blocked = isLlama ? (m.missing_on_disk ? "Dosya yok" : m.is_complete === false ? "Eksik dosya" : "") : m.has_strata_config ? "" : "Profil yok";
              const ctx = shortCtx(m.strata_config?.max_context ?? m.ini_config?.["ctx-size"]);
              const sub = m.strata_config?.model_name;
              const title = modelTitle(m);
              const running = isRunning(m);
              const starting = isStarting(m);
              return (
                <Row
                  key={modelKey(m)}
                  active={modelKey(m) === modelKey(selectedModel)}
                  onClick={() => selectModel(m)}
                  lead={<ModelBrandIcon name={title || m.id} size={22} />}
                  title={title}
                  meta={[m.quant, `${m.size_gb} GB`, ctx && `${ctx} context`, isLlama && "llama.cpp", sub && sub.toLowerCase() !== title.toLowerCase() && sub].filter(Boolean).join(",  ")}
                  right={
                    <>
                      {running ? <Tag tone="on">Çalışıyor</Tag> : starting ? <Tag tone="warn">Yükleniyor</Tag> : drafts[modelKey(m)] ? <Tag tone="warn">Kaydedilmedi</Tag> : blocked ? <Tag>{blocked}</Tag> : null}
                      {!running && !starting && blocked === "" && (
                        <IconButton icon={Play} label={on ? `${title} modeline geç` : `${title} modelini başlat`} disabled={busy || !canStart(m, status)} onClick={() => { selectModel(m); engineAction(on ? "restart" : "start", m); }} />
                      )}
                      <IconButton icon={SlidersHorizontal} label={`${title} ayarları`} onClick={() => { selectModel(m); go("model-settings"); }} />
                    </>
                  }
                />
              );
            })}
          </div>
        )}
      </Section>
    </>
  );
}
