import React, { useState } from "react";
import { CircleCheck, Cog, Lock, Pencil, RefreshCw, Trash2, Zap } from "lucide-react";
import { api } from "../../api.js";
import { Button } from "../ui.jsx";
import { confirmAction } from "../../utils/confirmDialog.js";
import { FIELD, SAMPLING_PRESETS, enginePreview, fieldsOf, modelKey, percentOf, presetOf, traitsOf } from "../../utils/modelSettings.js";
import { ENGINES, engineOf } from "../../utils/engines.js";
import { updateView } from "../../utils/strataUpdate.js";
import { StrataUpdateBody } from "../StrataUpdatePanel.jsx";
import { Choices, Group, Module, Notice, OtherValue, Output, Range, Row, Switch, ValueInput } from "./kit.jsx";
import { PathField, roleName } from "./AddModel.jsx";
import { engineState, modelTitle, shortCtx } from "./ModelsPage.jsx";
import { speedText, useIoGuard } from "./useIoGuard.js";

function FieldControl({ field: f, form, ctx, edit, disabled }) {
  const join = f.join?.(ctx);
  const value = join ? join.read(form) : form[f.key];
  const change = (v) => edit(join ? join.write(v, form) : { [f.key]: v });
  const off = disabled || Boolean(f.locked?.(ctx));
  if (f.type === "switch") return <Switch checked={value} onChange={change} label={f.label} disabled={off} />;
  if (f.type === "range") return <Range value={value} onChange={change} min={f.min} max={f.max} step={f.step} digits={f.digits} label={f.label} disabled={off} />;
  if (f.type === "text") return <ValueInput value={value} onCommit={change} label={f.label} width={f.width} placeholder={f.placeholder} disabled={off} mono={false} />;
  const options = typeof f.options === "function" ? f.options(ctx) : f.options;
  return (
    <>
      <Choices value={value} onChange={change} options={options} label={f.label} disabled={off} />
      {f.input && <OtherValue value={value} options={options} onCommit={change} label={f.label} disabled={off} />}
      {f.unit && <span className="set-unit">{f.unit}</span>}
    </>
  );
}

const SSD_LIMITS = [200, 400, 600, 800, 1000].map((v) => ({ value: v, label: String(v) }));

function SsdCard({ toast }) {
  const { guard, change, busy } = useIoGuard(toast);
  const { config = {}, telemetry: t } = guard || {};
  const setLimit = (v) => {
    const n = Math.round(Number(v));
    if (n >= 25 && n <= 1200) change({ max_mb_s: n });
    else toast?.("Sınır 25 ile 1200 MB/sn arasında olmalı.", "err");
  };
  return (
    <Module id="ssd" sub={!guard ? "Okunuyor" : config.enabled ? `Açık, en çok ${config.max_mb_s} MB/sn` : "Kapalı"} actions={t && (t.pause_count > 0 || t.peak_mb_s > 0) && <Button variant="ghost" onClick={() => change({ reset_stats: true })}>Ölçümü sıfırla</Button>}>
      <Row id="ssd-guard" title="SSD koruması" desc="Model yüklenirken disk ısınmasın diye hızı sınırlar.">
        {t?.throttling && <span className="set-tag" data-tone="warn">Yavaşlatıyor</span>}
        <Switch label="SSD koruması" checked={config.enabled} disabled={busy || !guard} onChange={(v) => change({ enabled: v })} />
      </Row>
      <Row id="ssd-limit" title="En yüksek disk hızı" desc="25 ile 1200 arası, önerilen 800.">
        <Choices label="En yüksek disk hızı" value={config.max_mb_s ?? 800} disabled={busy || !guard} onChange={setLimit} options={SSD_LIMITS} />
        <OtherValue label="En yüksek disk hızı" value={config.max_mb_s ?? 800} options={SSD_LIMITS} onCommit={setLimit} disabled={busy || !guard} />
        <span className="set-unit">MB/sn</span>
      </Row>
      <Row id="ssd-priority" title="Motoru düşük öncelikte çalıştır" desc="SSD koruması açıkken Windows ve tarayıcı akıcı kalır.">
        <Switch label="Motoru düşük öncelikte çalıştır" checked={config.low_priority ?? true} disabled={busy || !guard} onChange={(v) => change({ low_priority: v })} />
      </Row>
      {t && (
        <p className="set-note pt-3">
          Şu an {speedText(t.read_bytes_s ?? t.read_mb_s * 1048576)} okuyor, {speedText(t.write_bytes_s ?? t.write_mb_s * 1048576)} yazıyor. En yüksek {speedText((t.peak_mb_s || 0) * 1048576)}. Toplam {Number(t.total_read_gb || 0).toFixed(1)} GB okudu, {Number(t.total_write_gb || 0).toFixed(1)} GB yazdı. {t.pause_count || 0} kez, toplam {((t.pause_ms_total || 0) / 1000).toFixed(1)} sn bekletildi.
        </p>
      )}
    </Module>
  );
}

function ModelFiles({ model, running, toast, onReloadModels, onRefreshStatus }) {
  const cfg = model.strata_config;
  const files = cfg?.files || {};
  const [edit, setEdit] = useState(null);
  const [busy, setBusy] = useState(false);
  const post = async (url, body, done) => {
    setBusy(true);
    try {
      const r = await api(url, { method: "POST", timeoutMs: 0, body: JSON.stringify(body) });
      if (!r?.ok) throw new Error(r?.error || "İşlem yapılamadı.");
      toast?.(done);
      setEdit(null);
      await onReloadModels?.();
      onRefreshStatus?.();
    } catch (e) {
      toast?.(e?.message || "İşlem yapılamadı.", "err");
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    const ok = await confirmAction({ title: "Modeli listeden kaldır", description: `${modelTitle(model)} ayarları silinecek. Model dosyaları diskte kalır.`, confirmText: "Kaldır" });
    if (ok) post("/api/strata/profile/delete", { config_path: cfg.config_path }, `${modelTitle(model)} kaldırıldı.`);
  };
  return (
    <Module
      id="files"
      sub={Object.keys(files).length ? `${Object.keys(files).length} dosya, ${model.size_gb} GB` : "Kayıtlı yol yok"}
      actions={
        <>
          <Button onClick={() => setEdit((e) => (e ? null : { shard1: files.model || files.shard1 || cfg.native_path || "", shard2: files.ple || files.shard2 || "", mmproj: files.mmproj || files.vision || "", mtp: files.mtp || "", loop: files.loop || "" }))}>
            <Pencil className="w-3.5 h-3.5" /> {edit ? "Vazgeç" : "Yolları değiştir"}
          </Button>
          <Button variant="danger" disabled={busy || running} title={running ? "Önce modeli durdur" : undefined} onClick={remove}>
            <Trash2 className="w-3.5 h-3.5" /> Listeden kaldır
          </Button>
        </>
      }
    >
      <div data-setting="model-files">
        {edit ? (
          <>
            <div className="set-form">
              {[["shard1", "Ana model"], ["shard2", "İkinci parça (PLE)"], ["mmproj", "Görsel (mmproj)"], ["mtp", "Hızlı yazım (MTP)"], ["loop", "Loop"]].map(([k, l]) => (
                <PathField key={k} label={l} value={edit[k]} onChange={(v) => setEdit((e) => ({ ...e, [k]: v }))} from={model.path} placeholder={k === "shard1" ? "" : "Yoksa boş bırak"} toast={toast} />
              ))}
            </div>
            <div className="flex justify-end pt-3">
              <Button variant="primary" disabled={busy} onClick={() => post("/api/models/configure", { id: model.id, strata_config_path: cfg.config_path, file_roles: edit }, "Dosya yolları kaydedildi.")}>Yolları kaydet</Button>
            </div>
          </>
        ) : Object.keys(files).length ? (
          Object.entries(files).map(([role, file]) => (
            <div key={role} className="flex items-baseline gap-4 border-b border-[var(--border-subtle)] py-2.5">
              <span className="w-36 shrink-0 text-[var(--text-secondary)]">{roleName(role)}</span>
              <span className="min-w-0 break-all font-mono text-[12px] text-[var(--text-muted)]">{String(file)}</span>
            </div>
          ))
        ) : (
          <p className="set-note py-3">Kayıtlı dosya yolu yok.</p>
        )}
      </div>
    </Module>
  );
}

/** Modeli çalıştıracak motor. Motoru modelin dosyaları belirler; öteki motor görünür ama seçilemez. */
function EnginePicker({ engine }) {
  return (
    <section aria-label="Motor">
      <h3 className="set-label">Motor</h3>
      <div className="set-engines" role="radiogroup" aria-label="Modeli çalıştıran motor">
        {ENGINES.map((e) => {
          const on = e.id === engine;
          const Icon = e.ready ? Zap : Cog;
          return (
            <button key={e.id} type="button" role="radio" aria-checked={on} disabled={!on} className="set-engine-card">
              <span>
                <Icon className="w-4 h-4" aria-hidden="true" />
                <b>{e.name}</b>
                {on ? <CircleCheck className="w-4 h-4" aria-hidden="true" /> : <Lock className="w-3.5 h-3.5" aria-hidden="true" />}
              </span>
              <small>{on ? "Bu model bununla çalışıyor" : e.note || "Motor değiştirme henüz yok"}</small>
            </button>
          );
        })}
      </div>
    </section>
  );
}

/** Bir ayarın şu anki değerinin ekranda yazan hâli. */
function shownValue(key, form, ctx) {
  const f = FIELD[key];
  const options = typeof f.options === "function" ? f.options(ctx) : f.options || [];
  return options.find((o) => String(o.value) === String(form[key] ?? ""))?.label ?? String(form[key] ?? "");
}
const low = (v) => String(v).toLocaleLowerCase("tr");
const SUMMARY = {
  answers: (f, v) => [`${shortCtx(f["ctx-size"])} bağlam`, `düşünme ${low(v("reasoning-effort"))}`],
  engine: (f, v, llama) => llama ? [`katman ${f["n-gpu-layers"]}`, `sohbet belleği ${f["cache-type-k"]}`] : [v("strata_resource_profile"), `ekran kartında ${v("strata_vram_reserve")} MiB boş`],
  sampling: (f) => [SAMPLING_PRESETS.find((p) => p.id === presetOf(f))?.label || "Özel", `yaratıcılık ${Number(f.temp || 0).toFixed(2)}`],
  server: (f, v, llama) => llama ? [`aynı anda ${f.parallel} istek`] : [Number(f.strata_idle_unload_s) ? `${v("strata_idle_unload_s")} boşta kalınca kapanır` : "Boşta kapanmaz", `aynı anda ${v("strata_parallel")} istek`],
  advanced: (f) => [f.strata_extra_args ? "Ek seçenek yazılı" : "Ender gereken Strata seçenekleri"],
};

/** Modelin penceresi: motoru ve bütün ayarları, açılıp kapanan kartlarda. */
export default function ModelSettings({ status, modelsData, selectedModel, modelForm, modelDraft, editModel, toast, onReloadModels, onRefreshStatus, openAdd }) {
  const engine = engineState(status, modelsData);
  if (!selectedModel) return modelsData && <Notice action={<Button onClick={() => openAdd("")}>Model ekle</Button>}>Bu ayarlar bir modele ait ve henüz model yok.</Notice>;
  const cfg = selectedModel.strata_config;
  const llama = engineOf(selectedModel) === "llama";
  const ready = llama || Boolean(selectedModel.has_strata_config && cfg);
  const ctx = traitsOf(selectedModel);
  const fields = fieldsOf(selectedModel);
  const keysOf = (f) => f.join?.(ctx)?.keys || [f.key];
  const isChanged = (f) => keysOf(f).some((k) => k in modelDraft);
  const revert = (f) => editModel(Object.fromEntries(keysOf(f).map((k) => [k, undefined])));

  return (
    <>
      <EnginePicker engine={engineOf(selectedModel)} />
      {!ready && <Notice tone="warn" action={<Button onClick={() => openAdd(selectedModel.path || "")}>Kurulumu tamamla</Button>}>Bu modelin kurulumu bitmedi, ayarları kurulumdan sonra açılır.</Notice>}
      {Object.keys(SUMMARY).map((page) => {
        const own = fields.filter((f) => f.page === page);
        if (!own.length) return null;
        const groups = [...new Set(own.map((f) => f.group))];
        const changed = own.filter(isChanged).length + (page === "answers" && "compaction_threshold" in modelDraft ? 1 : 0);
        return (
          <Module key={page} id={page} sub={SUMMARY[page](modelForm, (k) => shownValue(k, modelForm, ctx), llama).join(", ")} badge={changed > 0 && <span className="set-tag" data-tone="warn">{changed} değişti</span>}>
            {page === "sampling" && (
              <Row id="preset" title="Ne için kullanacaksın?" desc="Aşağıdaki değerleri birlikte değiştirir.">
                <Choices label="Hazır örnekleme ayarı" value={presetOf(modelForm)} disabled={!ready} onChange={(id) => editModel(SAMPLING_PRESETS.find((p) => p.id === id).set)} options={SAMPLING_PRESETS.map((p) => ({ value: p.id, label: p.label, title: p.desc }))} />
              </Row>
            )}
            {groups.map((g) => (
              <Group key={g} title={g}>
                {own.filter((f) => f.group === g).map((f) => {
                  const noVision = f.key === "strata_vision" && cfg && !cfg.has_vision_mmproj;
                  return (
                    <Row key={f.key} id={f.key} title={f.label} desc={noVision ? "Bu modelin görsel dosyası yok. Aşağıdaki Dosyalar kartından ekleyebilirsin." : typeof f.desc === "function" ? f.desc(modelForm, ctx) : f.desc} changed={isChanged(f)} onRevert={() => revert(f)}>
                      <FieldControl field={f} form={modelForm} ctx={ctx} edit={editModel} disabled={!ready} />
                    </Row>
                  );
                })}
                {g === "Uzunluk" && (
                  <Row id="compaction" title="Dolunca özetle" desc={`Sohbet en geç %${modelForm.compaction_threshold} dolunca eski mesajlar özetlenir. Mesajlar silinmez.`} changed={"compaction_threshold" in modelDraft} onRevert={() => editModel({ compaction_threshold: undefined })}>
                    <FieldControl field={FIELD.compaction_threshold} form={modelForm} ctx={ctx} edit={(patch) => editModel({ compaction_threshold: String(percentOf(patch.compaction_threshold)) })} disabled={!ready} />
                  </Row>
                )}
              </Group>
            ))}
          </Module>
        );
      })}
      {ready && !llama && <ModelFiles key={modelKey(selectedModel)} model={selectedModel} running={engine.isLive(selectedModel)} toast={toast} onReloadModels={onReloadModels} onRefreshStatus={onRefreshStatus} />}
    </>
  );
}

/** Motorun penceresi: bütün modelleri için geçerli olanlar. */
export function EngineSettings({ status, modelsData, selectedModel, modelForm, strataUpdate, toast, engineAction }) {
  const engine = engineState(status, modelsData);
  const update = updateView(strataUpdate, { modelUp: engine.up });
  const ready = Boolean(selectedModel?.strata_config);
  return (
    <>
      <h3 className="set-label">Bütün Strata modelleri için geçerli</h3>
      <Module id="engine-version" sub={update.id === "none" && !strataUpdate.info ? "Henüz denetlenmedi" : update.id === "none" ? "Güncel" : update.title} badge={update.id === "offer" && <span className="set-tag" data-tone="info">Yeni</span>}>
        <div data-setting="engine-update">
          <StrataUpdateBody strata={strataUpdate} modelUp={engine.kind === "strata" && engine.up} cloud={Boolean(status?.active?.cloud_provider)} onStartModel={() => engineAction("start")} />
          {update.id === "none" && <div className="upd-actions"><Button disabled={strataUpdate.checking} onClick={() => strataUpdate.check(true)}><RefreshCw className={`w-3.5 h-3.5 ${strataUpdate.checking ? "animate-spin" : ""}`} aria-hidden="true" /> {strataUpdate.checking ? "Aranıyor" : "Güncelleme ara"}</Button></div>}
        </div>
      </Module>
      <SsdCard toast={toast} />
      {ready && (
        <Module id="command" sub={`${modelTitle(selectedModel)} bu ayarlarla böyle başlar`}>
          <div data-setting="engine-command" className="pt-1">
            <Output text={enginePreview(modelForm, engine.port, selectedModel.strata_config.user_args || [])} label="Başlatma komutu" />
          </div>
        </Module>
      )}
      {ENGINES.filter((e) => !e.ready).map((e) => (
        <section key={e.id} className="set-engine-card" aria-disabled="true">
          <span><Cog className="w-4 h-4" aria-hidden="true" /><b>{e.name}</b><Lock className="w-3.5 h-3.5" aria-hidden="true" /></span>
          <small>{e.note}. Hazır olunca ayarları burada açılacak.</small>
        </section>
      ))}
    </>
  );
}
