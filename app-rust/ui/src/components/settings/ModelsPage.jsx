import React, { useEffect, useEffectEvent, useMemo, useState } from "react";
import { ChevronRight, Cog, Columns2, FolderPlus, Play, Plus, RefreshCw, RotateCcw, SlidersHorizontal, Square, Zap } from "lucide-react";
import { Button, Mark } from "../ui.jsx";
import ModelBrandIcon from "../ModelBrandIcon.jsx";
import { SearchInput } from "../studio/StudioPrimitives.jsx";
import { foldTr } from "../../utils/chatHelpers.js";
import { ENGINE, engineList, engineOf } from "../../utils/engines.js";
import { modelTitle } from "../../utils/pickModels.js";
import { updateView } from "../../utils/strataUpdate.js";
import { modelKey } from "../../utils/modelSettings.js";
import { Choices, Empty, More, Notice, SectionPage, Switch, Tile } from "./kit.jsx";
import { speedText, useIoGuard } from "./useIoGuard.js";

export const shortCtx = (n) => {
  const v = Number(n || 0);
  return !v ? "" : v >= 1048576 ? `${Math.round(v / 1048576)}M` : v >= 1024 ? `${Math.round(v / 1024)}K` : String(v);
};
export { modelTitle };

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
  const llama = status?.services?.llama || {};
  if (!up && !starting && (llama.running || llama.starting)) {
    const activeId = id(status?.active?.model || modelsData?.active?.model);
    const on = Boolean(llama.running);
    return {
      kind: "llama",
      svc: llama,
      up: on,
      starting: !on,
      isLive: (m) => engineOf(m) === "llama" && Boolean(activeId) && [id(m.in_ini), id(m.id)].includes(activeId),
      doing: on ? "Çalışıyor" : "Yükleniyor",
      live: null,
      port: llama.port || 0,
      name: status?.active?.model || "",
    };
  }
  return { kind: "strata", svc, up, starting, isLive, doing, live, port: svc.port || modelsData?.strata_port || 18500, name: svc.active_model_name || svc.active_model_id || "" };
}

export function EngineTag({ engine }) {
  return (
    <span className="set-engine-tag">
      <Zap className="w-3 h-3" aria-hidden="true" />
      {ENGINE[engine].name}
    </span>
  );
}

/** Bu model şu an açılabilir mi: kurulumu bitmiş ve motoru kurulu. */
function canStart(m, status) {
  if (engineOf(m) === "strata") return Boolean(m.has_strata_config);
  return !m.missing_on_disk && m.is_complete !== false && engineList(status).find((e) => e.id === "llama").usable;
}

function Gauge({ name, pct, detail }) {
  const p = Math.min(100, Math.max(0, Math.round(Number(pct) || 0)));
  const r = 27;
  const c = 2 * Math.PI * r;
  return (
    <div className="set-gauge" data-level={p >= 92 ? "full" : p >= 80 ? "high" : undefined} role="meter" aria-label={name} aria-valuenow={p} aria-valuemin={0} aria-valuemax={100}>
      <span className="set-gauge-ring">
        <svg width="66" height="66" viewBox="0 0 66 66" fill="none" strokeWidth="6" aria-hidden="true">
          <circle cx="33" cy="33" r={r} className="set-gauge-track" />
          {p > 0 && <circle cx="33" cy="33" r={r} className="set-gauge-fill" strokeLinecap="round" strokeDasharray={`${(c * p) / 100} ${c}`} transform="rotate(-90 33 33)" />}
        </svg>
        <b>%{p}</b>
      </span>
      <span className="set-gauge-text">
        {name}
        <small>{detail}</small>
      </span>
    </div>
  );
}

function Hardware({ hardware, guard }) {
  const { gpu, cpu, ram, disk } = hardware || {};
  const list = (...parts) => parts.filter(Boolean).join(", ");
  const gb = (mb) => (Number(mb || 0) / 1024).toFixed(1);
  const t = guard?.telemetry;
  const bytes = t ? (t.read_bytes_s ?? t.read_mb_s * 1048576) + (t.write_bytes_s ?? t.write_mb_s * 1048576) : 0;
  if (!gpu && !cpu && !ram) return null;
  return (
    <div className="set-run-side">
      <div className="set-gauges">
        {gpu && <Gauge name="Ekran belleği" pct={(gpu.vram_used_mb / gpu.vram_total_mb) * 100} detail={`${gb(gpu.vram_used_mb)} / ${gb(gpu.vram_total_mb)} GB`} />}
        {ram && <Gauge name="RAM" pct={(ram.used_gb / ram.total_gb) * 100} detail={`${ram.used_gb} / ${ram.total_gb} GB`} />}
        {gpu && <Gauge name="Ekran kartı" pct={gpu.util_pct} detail={list(gpu.temp_c !== undefined && `${Math.round(gpu.temp_c)}°C`, Number(gpu.power_w) > 0 && `${Math.round(gpu.power_w)} W`)} />}
        {cpu && <Gauge name="İşlemci" pct={cpu.util_pct} detail={list(cpu.temp_c != null && `${Math.round(cpu.temp_c)}°C`, cpu.power_w != null && `${Math.round(cpu.power_w)} W`)} />}
      </div>
      {(disk || t) && (
        <p className="set-run-disk">
          {disk && <span>Disk {disk.drive || "C:"} {Math.round(disk.used_gb)} / {Math.round(disk.total_gb)} GB</span>}
          {t && <span>SSD {speedText(bytes)}{!guard.config?.enabled ? ", koruma kapalı" : t.throttling ? ", yavaşlatılıyor" : `, sınır ${guard.config.max_mb_s} MB/sn`}</span>}
        </p>
      )}
    </div>
  );
}

function RunningModel({ engine, running, candidate, status, guard, busy, engineAction, openModel, managed, unsaved }) {
  const { live } = engine;
  const shown = running || (engine.up || engine.starting ? null : candidate);
  const title = running ? modelTitle(running) : engine.up || engine.starting ? engine.name || "Model" : shown ? modelTitle(shown) : "Çalışan model yok";
  const log = engine.starting && engine.svc.log_tail?.at?.(-1);
  return (
    <section className="set-run" data-state={engine.up ? "on" : engine.starting ? "wait" : "off"} data-setting="engine-status" aria-label="Çalışan model">
      <div className="set-run-main">
        <div className="set-run-head">
          <span className="set-run-icon"><ModelBrandIcon name={title} size={36} /></span>
          <div className="min-w-0">
            <h3 title={title}>{title}</h3>
            <div className="set-run-state" role="status">
              <Mark state={engine.up ? "on" : engine.starting ? "wait" : "off"} busy={engine.starting || ["reading", "generating"].includes(live?.state)} />
              {engine.doing}
              {(engine.up || engine.starting || shown) && <EngineTag engine={shown ? engineOf(shown) : engine.kind} />}
              {unsaved && <span className="set-tag" data-tone="warn">Kaydedilmedi</span>}
            </div>
          </div>
        </div>
        {engine.up && live?.ctx_limit > 0 && (
          <div className="set-run-ctx">
            <div><span>Sohbet belleği</span><b>{Number(live.ctx_used || 0).toLocaleString("tr-TR")} / {shortCtx(live.ctx_limit)}</b></div>
            <span className="set-run-bar"><i style={{ width: `${Math.min(100, ((live.ctx_used || 0) / live.ctx_limit) * 100)}%` }} /></span>
          </div>
        )}
        {engine.up && !managed && engine.kind === "strata" && <p className="set-note">Bu model Minus dışında başlatıldı.</p>}
        {log && <p className="set-run-log" title={log}>{log}</p>}
        <div className="set-actions">
          {!engine.up && !engine.starting && shown && canStart(shown, status) && (
            <Button variant="primary" size="md" disabled={busy} onClick={() => engineAction("start", shown)}>
              <Play className="w-3.5 h-3.5 fill-current" /> Başlat
            </Button>
          )}
          {shown && (
            <Button variant={engine.up ? "primary" : "secondary"} size="md" onClick={() => openModel(shown)}>
              <SlidersHorizontal className="w-3.5 h-3.5" /> Ayarlar
            </Button>
          )}
          {engine.up && (
            <Button size="md" disabled={busy} onClick={() => engineAction("restart", running || candidate)}>
              <RotateCcw className="w-3.5 h-3.5" /> Yeniden başlat
            </Button>
          )}
          {(engine.up || engine.starting) && (
            <Button size="md" disabled={busy} onClick={() => engineAction("stop", running || candidate)}>
              <Square className="w-3 h-3" /> {engine.up ? "Durdur" : "Vazgeç"}
            </Button>
          )}
        </div>
      </div>
      <Hardware hardware={status?.hardware} guard={guard} />
    </section>
  );
}

function ModelCard({ m, status, unsaved, busy, engineUp, onOpen, onStart, onFinish }) {
  const name = modelTitle(m);
  const llama = engineOf(m) === "llama";
  const ready = llama || m.has_strata_config;
  const blocked = llama && (m.missing_on_disk ? "Dosyası diskte yok" : m.is_complete === false ? "Dosyaları eksik" : canStart(m, status) ? "" : "llama.cpp kurulu değil");
  return (
    <div className="set-model">
      <div className="set-model-head">
        <span className="set-model-icon"><ModelBrandIcon name={name} size={24} /></span>
        <button type="button" className="set-model-open" title={name} aria-label={`${name}: ayarları aç`} onClick={onOpen}>
          <span>{name}</span>
          {blocked ? <small><Mark state="wait" /> {blocked}</small> : !ready ? <small><Mark state="wait" /> Kurulumu bitmedi</small> : unsaved ? <small><Mark state="wait" /> Kaydedilmedi</small> : null}
        </button>
        <ChevronRight className="w-[18px] h-[18px] shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
      </div>
      <dl className="set-model-facts">
        <div><dt>Bağlam</dt><dd>{shortCtx(m.strata_config?.max_context ?? m.ini_config?.["ctx-size"]) || "Seçilmedi"}</dd></div>
        <div><dt>Boyut</dt><dd>{m.size_gb} GB</dd></div>
        <div><dt>Biçim</dt><dd title={m.quant}>{m.quant || "Bilinmiyor"}</dd></div>
      </dl>
      <div className="set-model-foot">
        <EngineTag engine={engineOf(m)} />
        {ready ? (
          <Button disabled={busy || Boolean(blocked)} onClick={onStart}>{engineUp ? "Buna geç" : "Başlat"}</Button>
        ) : (
          <Button onClick={onFinish}>Kurulumu tamamla</Button>
        )}
      </div>
    </div>
  );
}

const SORTS = [{ value: "name", label: "Ad" }, { value: "size", label: "Boyut" }, { value: "ctx", label: "Bağlam" }];
/** Bundan çok model olunca arama ve sıralama görünür. */
const MANY = 6;

function Models({ models, total, query, setQuery, sort, setSort, running, render, loaded, onAdd }) {
  return (
    <section data-setting="model-list" aria-label="Modeller">
      <div className="set-sec">
        <h3>{running ? "Öteki modeller" : "Modellerin"}</h3>
        {total > 0 && <span>{query.trim() && models.length !== total ? `${models.length} / ${total}` : total}</span>}
        {total > MANY && (
          <div className="set-actions">
            <SearchInput value={query} onChange={setQuery} placeholder="Model ara" className="w-44" />
            <Choices label="Sıralama" value={sort} onChange={setSort} options={SORTS} />
          </div>
        )}
      </div>
      <More items={models} first={12} step={24} noun="model" reset={`${query}|${sort}`} className="set-models" render={render} />
      {loaded && models.length === 0 && (total > 0 || !running) && (
        <div className="set-card">
          <Empty title={total ? `"${query}" adında model yok` : "Henüz model yok"} desc={total ? "" : "Model klasörünü göster; Minus dosyaları tanıyıp hazırlar. Dosyaların yerinde kalır."} action={!total && <Button variant="primary" onClick={onAdd}>Model ekle</Button>} />
        </div>
      )}
      {loaded && total === 0 && running && <p className="set-note">Başka model yok.</p>}
    </section>
  );
}

function Engines({ engines, strataUpdate, openSheet }) {
  return (
    <section data-setting="engines" aria-label="Motorlar">
      <div className="set-sec"><h3>Motorlar</h3></div>
      <div className="set-card set-list">
        {engines.map((e) =>
          e.ready ? (
            <button key={e.id} type="button" className="set-list-row" data-open-sheet="engine" onClick={() => openSheet("engine")}>
              <Tile icon={Zap} tone="green" size={36} />
              <span className="set-list-text">
                {e.name}
                <small>{strataUpdate.active ? "Güncelleniyor" : strataUpdate.hasUpdate ? "Güncelleme var" : e.installed === false ? "Kurulu değil" : e.running ? `Çalışıyor, ${e.models} model` : `${e.models} model`}</small>
              </span>
              {(strataUpdate.hasUpdate || strataUpdate.active) && <Mark state="info" label="Güncelleme var" />}
              <ChevronRight className="w-[18px] h-[18px] shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
            </button>
          ) : (
            <div key={e.id} className="set-list-row" aria-disabled="true">
              <Tile icon={Cog} tone="gray" size={36} />
              <span className="set-list-text">{e.name}<small>{e.note}</small></span>
            </div>
          ),
        )}
      </div>
    </section>
  );
}

function CloudList({ cloud, openSheet }) {
  const { providers, activeId, activateProvider, busyMap } = cloud;
  // Kullanılan ve anahtarı olanlar önce gelir; liste uzayınca gerisi pencerede aranır.
  const sorted = [...providers].sort((a, b) => Number(b.id === activeId) - Number(a.id === activeId) || Number(Boolean(b.has_key)) - Number(Boolean(a.has_key)));
  const shown = sorted.slice(0, 4);
  return (
    <section aria-label="Bulut modelleri">
      <div className="set-sec">
        <h3>Bulut</h3>
        <div className="set-actions"><Button variant="ghost" data-open-sheet="cloud" onClick={() => openSheet("cloud")}><Plus className="w-3.5 h-3.5" /> Ekle</Button></div>
      </div>
      <div className="set-card set-list">
        {shown.map((p) => {
          const active = p.id === activeId;
          return (
            <div key={p.id} className="set-list-row">
              <span className="set-list-logo"><ModelBrandIcon name={`${p.provider} ${p.name}`} size={20} /></span>
              <button type="button" className="set-list-text" title={p.name} onClick={() => openSheet("cloud")}>
                <span className="truncate">{p.name}</span>
                <small>{active ? `Kullanılıyor: ${p.model}` : p.has_key ? "Anahtar kayıtlı" : "Bağlı değil"}</small>
              </button>
              {p.has_key ? <Switch label={`${p.name} modelini kullan`} checked={active} disabled={Boolean(busyMap[`act:${p.id}`] || busyMap["act:local"])} onChange={() => activateProvider(active ? "local" : p.id)} /> : <Button onClick={() => openSheet("cloud")}>Bağla</Button>}
            </div>
          );
        })}
        {shown.length === 0 && <p className="set-note p-3">Henüz bağlantı yok.</p>}
        {sorted.length > shown.length && <button type="button" className="set-list-all" onClick={() => openSheet("cloud")}>{sorted.length - shown.length} sağlayıcı daha</button>}
      </div>
    </section>
  );
}

export default function ModelsPage({ status, modelsData, selectedModel, drafts, selectModel, engineAction, isBusy, toast, onPollStatus, strataUpdate, onOpenCompare, openSheet, openAdd, cloud }) {
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState("name");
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
  const update = updateView(strataUpdate, { modelUp: engine.up });
  // Sıra başlatınca ya da kaydedince değişmez: hazır olanlar önce, sonra seçilen sıra, sonra ad.
  const models = useMemo(() => {
    const score = (m) => (m.has_strata_config || (engineOf(m) === "llama" && !m.missing_on_disk) ? 2 : 0) + (m.is_complete ? 1 : 0);
    const ctx = (m) => Number(m.strata_config?.max_context ?? m.ini_config?.["ctx-size"] ?? 0);
    const by = { size: (a, b) => Number(b.size_gb || 0) - Number(a.size_gb || 0), ctx: (a, b) => ctx(b) - ctx(a) }[sort];
    return (modelsData?.models || [])
      .filter((m) => m.kind !== "embedding")
      .sort((a, b) => score(b) - score(a) || by?.(a, b) || modelTitle(a).localeCompare(modelTitle(b), "tr") || modelKey(a).localeCompare(modelKey(b)));
  }, [modelsData, sort]);
  const running = models.find(engine.isLive);
  const idle = !engine.up && !engine.starting;
  const candidate = selectedModel || models[0];
  const top = running || (idle ? candidate : null);
  const others = models.filter((m) => m !== top);
  const words = foldTr(query.trim());
  const shown = others.filter((m) => foldTr(`${modelTitle(m)} ${m.id} ${m.quant || ""}`).includes(words));
  const busy = isBusy("engine") || engine.starting;
  const open = (m) => {
    selectModel(m);
    openSheet("model");
  };

  return (
    <SectionPage
      title="Modeller"
      desc={modelsData ? `${models.length} model${cloud.activeId !== "local" ? ", bulut modeli kullanılıyor" : ""}` : "Modeller okunuyor"}
      actions={
        <>
          {onOpenCompare && models.length > 1 && (
            <Button size="md" data-testid="open-compare-btn" data-setting="compare" onClick={onOpenCompare}>
              <Columns2 className="w-3.5 h-3.5" /> Karşılaştır
            </Button>
          )}
          <Button size="md" variant="primary" data-open-sheet="add" onClick={() => openAdd("")}>
            <FolderPlus className="w-3.5 h-3.5" /> Model ekle
          </Button>
        </>
      }
    >
      {update.id !== "none" && (
        <Notice tone={update.id === "failed" ? "danger" : "info"} action={<Button onClick={() => openSheet("engine")}>{update.id === "offer" ? "İncele" : "Göster"}</Button>}>{update.title}</Notice>
      )}
      <RunningModel engine={engine} running={running} candidate={candidate} status={status} guard={guard} busy={isBusy("engine")} engineAction={engineAction} openModel={open} managed={engine.svc.managed_by_minus ?? modelsData?.strata_managed} unsaved={Boolean(top && drafts[modelKey(top)])} />
      <div className="set-models-cols">
        <Models
          models={shown}
          total={others.length}
          running={Boolean(top)}
          query={query}
          setQuery={setQuery}
          sort={sort}
          setSort={setSort}
          loaded={Boolean(modelsData)}
          onAdd={() => openAdd("")}
          render={(m) => (
            <ModelCard
              key={modelKey(m)}
              m={m}
              status={status}
              unsaved={Boolean(drafts[modelKey(m)])}
              busy={busy}
              engineUp={engine.up}
              onOpen={() => open(m)}
              onFinish={() => openAdd(m.path || "")}
              onStart={() => {
                selectModel(m);
                engineAction(engine.up ? "restart" : "start", m);
              }}
            />
          )}
        />
        <div className="set-col">
          <Engines engines={engineList(status, modelsData)} strataUpdate={strataUpdate} openSheet={openSheet} />
          <CloudList cloud={cloud} openSheet={openSheet} />
        </div>
      </div>
    </SectionPage>
  );
}
