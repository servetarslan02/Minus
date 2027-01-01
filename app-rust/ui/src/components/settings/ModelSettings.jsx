import React, { useState } from "react";
import { CircleCheck, Cog, Lock, Pencil, RefreshCw, Trash2, Zap } from "lucide-react";
import { api } from "../../api.js";
import { Button } from "../ui.jsx";
import { confirmAction } from "../../utils/confirmDialog.js";
import { FIELD, SAMPLING_PRESETS, enginePreview, fieldsFor, modelKey, presetOf } from "../../utils/modelSettings.js";
import { ENGINES, engineOf } from "../../utils/engines.js";
import { Choices, Group, Module, Notice, Output, Range, Row, Switch, ValueInput } from "./kit.jsx";
import { PathField, roleName } from "./AddModel.jsx";
import { engineState, modelTitle, shortCtx } from "./ModelsPage.jsx";
import { speedText, useIoGuard } from "./useIoGuard.js";

function FieldControl({ field: f, form, ctx, edit, disabled }) {
  const value = form[f.key];
  const change = (v) => edit({ [f.key]: v });
  const off = disabled || Boolean(f.locked?.(ctx));
  if (f.type === "switch") return <Switch checked={value} onChange={change} label={f.label} disabled={off} />;
  if (f.type === "range") return <Range value={value} onChange={change} min={f.min} max={f.max} step={f.step} digits={f.digits} label={f.label} disabled={off} />;
  if (f.type === "text") return <ValueInput value={value} onCommit={change} label={f.label} width={f.width} placeholder={f.placeholder} disabled={off} mono={false} />;
  const options = typeof f.options === "function" ? f.options(ctx) : f.options;
  return (
    <>
      <Choices value={value} onChange={change} options={options} label={f.label} disabled={off} />
      {f.input && <ValueInput value={value} onCommit={change} label={`${f.label}: başka değer`} disabled={off} />}
      {f.unit && <span className="set-unit">{f.unit}</span>}
    </>
  );
}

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
        <Choices label="En yüksek disk hızı" value={config.max_mb_s ?? 800} disabled={busy || !guard} onChange={setLimit} options={[200, 400, 600, 800, 1000].map((v) => ({ value: v, label: String(v) }))} />
        <ValueInput label="En yüksek disk hızı: başka değer" value={config.max_mb_s ?? 800} onCommit={setLimit} disabled={busy || !guard} />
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

/** Modeli çalıştıracak motor. Hazır olmayan motor görünür ama seçilemez; motor modelin dosyalarıyla belirlenir. */
function EnginePicker({ engine }) {
  return (
    <section aria-label="Motor">
      <h3 className="set-label">Motor</h3>
      <div className="set-engines" role="radiogroup" aria-label="Modeli çalıştıran motor">
        {ENGINES.map((e) => {
          const on = e.id === engine;
          const Icon = e.ready ? Zap : Cog;
          return (
            <button key={e.id} type="button" role="radio" aria-checked={on} disabled={!e.ready} className="set-engine-card">
              <span>
                <Icon className="w-4 h-4" aria-hidden="true" />
                <b>{e.name}</b>
                {on ? <CircleCheck className="w-4 h-4" aria-hidden="true" /> : !e.ready && <Lock className="w-3.5 h-3.5" aria-hidden="true" />}
              </span>
              <small>{on ? "Bu model bununla çalışıyor" : e.note}</small>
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
  engine: (f, v) => [v("strata_resource_profile"), `ekran kartında ${v("strata_vram_reserve")} MiB boş`],
  sampling: (f) => [SAMPLING_PRESETS.find((p) => p.id === presetOf(f))?.label || "Özel", `yaratıcılık ${Number(f.temp || 0).toFixed(2)}`],
  server: (f, v) => [Number(f.strata_idle_unload_s) ? `${v("strata_idle_unload_s")} boşta kalınca kapanır` : "Boşta kapanmaz", `aynı anda ${v("strata_parallel")} istek`],
};

/** Modelin penceresi: motoru ve bütün ayarları, açılıp kapanan kartlarda. */
export default function ModelSettings({ status, modelsData, selectedModel, modelForm, modelDraft, editModel, toast, onReloadModels, onRefreshStatus, openAdd }) {
  const engine = engineState(status, modelsData);
  if (!selectedModel) return modelsData && <Notice action={<Button onClick={() => openAdd("")}>Model ekle</Button>}>Bu ayarlar bir modele ait ve henüz model yok.</Notice>;
  const cfg = selectedModel.strata_config;
  const ready = Boolean(selectedModel.has_strata_config && cfg);
  const family = `${selectedModel.id || ""} ${selectedModel.name || ""} ${cfg?.arch || ""}`;
  const ctx = { glimmer: /glimmer/i.test(family), qwen4: !/glimmer/i.test(family) && /qwen4/i.test(family) };
  const fields = fieldsFor(engineOf(selectedModel));
  const rawPct = Number(modelForm.compaction_threshold) || 0.95;
  const compactAt = Math.min(98, Math.max(50, Math.round(rawPct <= 1 ? rawPct * 100 : rawPct)));

  return (
    <>
      <EnginePicker engine={engineOf(selectedModel)} />
      {!ready && <Notice tone="warn" action={<Button onClick={() => openAdd(selectedModel.path || "")}>Kurulumu tamamla</Button>}>Bu modelin kurulumu bitmedi, ayarları kurulumdan sonra açılır.</Notice>}
      {Object.keys(SUMMARY).map((page) => {
        const own = fields.filter((f) => f.page === page);
        const groups = [...new Set(own.map((f) => f.group))];
        const changed = own.filter((f) => f.key in modelDraft).length;
        return (
          <Module key={page} id={page} sub={SUMMARY[page](modelForm, (k) => shownValue(k, modelForm, ctx)).join(", ")} badge={changed > 0 && <span className="set-tag" data-tone="warn">{changed} değişti</span>}>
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
                    <Row key={f.key} id={f.key} title={f.label} desc={noVision ? "Bu modelin görsel dosyası yok. Aşağıdaki Dosyalar kartından ekleyebilirsin." : typeof f.desc === "function" ? f.desc(modelForm, ctx) : f.desc} changed={f.key in modelDraft} onRevert={() => editModel({ [f.key]: undefined })}>
                      <FieldControl field={f} form={modelForm} ctx={ctx} edit={editModel} disabled={!ready} />
                    </Row>
                  );
                })}
                {g === "Uzunluk" && (
                  <Row id="compaction" title="Dolunca özetle" desc="Eski mesajları model özetler ve kaldığı yerden sürer. Mesajlar silinmez.">
                    <span className="set-note">En geç %{compactAt} dolunca</span>
                  </Row>
                )}
              </Group>
            ))}
          </Module>
        );
      })}
      {ready && <ModelFiles key={modelKey(selectedModel)} model={selectedModel} running={engine.isLive(selectedModel)} toast={toast} onReloadModels={onReloadModels} onRefreshStatus={onRefreshStatus} />}
    </>
  );
}

/** Motorun penceresi: bütün modelleri için geçerli olanlar. */
export function EngineSettings({ status, modelsData, selectedModel, modelForm, strataUpdate, toast }) {
  const engine = engineState(status, modelsData);
  const { info, active, hasUpdate } = strataUpdate;
  const ready = Boolean(selectedModel?.strata_config);
  return (
    <>
      <h3 className="set-label">Bütün Strata modelleri için geçerli</h3>
      <SsdCard toast={toast} />
      <Module id="engine-version" sub={active ? "Güncelleniyor" : hasUpdate ? `${info.items.length} güncelleme var` : info ? "Güncel" : "Henüz denetlenmedi"}>
        {(hasUpdate ? info.items : []).map((x) => (
          <Row key={x.component} title={x.title} desc={x.installed ? `${x.installed} yüklü, ${x.offered} çıktı` : `${x.offered} yüklenecek`} />
        ))}
        <Row id="engine-update" title={active ? "Güncelleme sürüyor" : hasUpdate ? "Yeni sürüme geç" : "Güncelleme"} desc={hasUpdate || active ? "Çalışan model kapanır, bitince yeniden açılır." : info ? "Yüklü sürüm en yenisi." : "Strata'nın yeni sürümü aranır."}>
          {hasUpdate || active ? (
            <Button variant="primary" onClick={strataUpdate.open}>{active ? "Gidişatı göster" : "Güncelle"}</Button>
          ) : (
            <Button disabled={strataUpdate.checking} onClick={() => strataUpdate.check(true)}><RefreshCw className={`w-3.5 h-3.5 ${strataUpdate.checking ? "animate-spin" : ""}`} /> {strataUpdate.checking ? "Aranıyor" : "Güncelleme ara"}</Button>
          )}
        </Row>
      </Module>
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
