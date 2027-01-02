import React, { useState } from "react";
import { Play, RotateCcw } from "lucide-react";
import { Button } from "../../common/ui.jsx";
import { EmptyState, PageActions, Row, Section, StatRow, Tabs, Tag } from "../common/StudioPrimitives.jsx";
import { FieldControl, PillGroup, SettingRow, ToggleSwitch, ValueInput } from "../common/SettingControls.jsx";
import ModelFiles from "./ModelFiles.jsx";
import { useIoGuard } from "../../../hooks/engine/useIoGuard.js";
import { useModelEngine } from "../../../hooks/engine/useModelEngine.js";
import { fmtSpeed } from "../../../utils/files/modelFiles.js";
import { FIELD, SAMPLING_PRESETS, fieldsOf, isFastest, modelKey, percentOf, presetOf, traitsOf } from "../../../utils/engine/modelSettings.js";
import { modelTitle } from "../../../utils/engine/pickModels.js";
import { MODEL_TABS, settingTitle } from "../../../utils/app/settingPlaces.js";

const SSD_LIMITS = ["200", "400", "600", "800", "1000"];

function SsdRows({ toast }) {
  const { guard, change, busy } = useIoGuard(toast);
  const cfg = guard?.config;
  const t = guard?.telemetry;
  const setLimit = (v) => {
    const n = Math.round(Number(v));
    if (n >= 25 && n <= 1200) change({ max_mb_s: n });
    else toast?.("SSD sınırı 25 ile 1200 MB/sn arasında olmalı.", "err");
  };
  const speed = (kind) => fmtSpeed(t?.[`${kind}_bytes_s`] ?? Math.round((t?.[`${kind}_mb_s`] || 0) * 1048576));
  return (
    <Section title="SSD koruması" desc="Uzun süren disk yükünde sürücünün ısınmasını önler. Kaydetmeden, hemen uygulanır.">
      <div className="st-list">
        <SettingRow id="ssd-guard" title="Isınma koruması" desc="İlk 6 saniye hız hep sınırsızdır. Sonrasında yalnızca disk uyarı sıcaklığına yaklaşırsa motoru aşağıdaki sınıra indirir.">
          {t?.throttling && <Tag tone="warn">Şu an yavaşlatıyor</Tag>}
          <ToggleSwitch label="SSD ısınma koruması" checked={Boolean(cfg?.enabled)} disabled={busy} onChange={(enabled) => change({ enabled })} />
        </SettingRow>
        <SettingRow id="ssd-limit" title="Disk ısınınca en yüksek hız" desc="25 ile 1200 MB/sn arası. Önerilen 800.">
          <PillGroup value={String(cfg?.max_mb_s || 800)} onChange={setLimit} options={SSD_LIMITS} label="SSD sınırı" disabled={busy} />
          <ValueInput value={cfg?.max_mb_s ?? 800} onCommit={setLimit} label="SSD sınırı: başka değer" disabled={busy} />
          <span className="text-[13px] text-[var(--text-muted)]">MB/sn</span>
        </SettingRow>
      </div>
      {t && (
        <div className="mt-5 flex flex-wrap items-end justify-between gap-4">
          <StatRow
            items={[
              ...(t.disk_temp_c ? [["Disk sıcaklığı", `${t.disk_temp_c}°C, uyarı ${t.disk_limit_c}°C`]] : []),
              ["Okuma", speed("read")],
              ["Yazma", speed("write")],
              ["En yüksek", fmtSpeed(Math.round((t.peak_mb_s || 0) * 1048576))],
              ["Toplam okunan", `${Number(t.total_read_gb || 0).toFixed(1)} GB`],
              ["Toplam yazılan", `${Number(t.total_write_gb || 0).toFixed(1)} GB`],
              ["Yavaşlatma", `${t.pause_count || 0} kez, ${((t.pause_ms_total || 0) / 1000).toFixed(1)} sn`],
            ]}
          />
          {(t.pause_count > 0 || t.peak_mb_s > 0) && <button type="button" className="st-link" onClick={() => change({ reset_stats: true })}>Sayaçları sıfırla</button>}
        </div>
      )}
    </Section>
  );
}

export default function ModelSettingsPage(props) {
  const { place, go, modelsData, selectedModel, modelForm, modelDraft, drafts, editModel, discardModelEdits, selectModel, saveModelConfig, engineAction, restartFor, setRestartFor, isBusy, toast } = props;
  const [tab, setTab] = useState(place.sub || "general");
  const { models, engine, profile, llama, hasProfile, ready, startable, isRunning } = useModelEngine({ ...props, live: false });

  if (!selectedModel) {
    return <EmptyState title={modelsData ? "Önce bir model seç" : "Modeller yükleniyor…"} desc={modelsData ? "Ayarlar her model için ayrı saklanır." : undefined} action={modelsData && <Button variant="primary" size="md" onClick={() => go("models")}>Modelleri aç</Button>} />;
  }

  const ctx = traitsOf(selectedModel);
  const fields = [...fieldsOf(selectedModel), FIELD.compaction_threshold];
  const keysOf = (f) => f.join?.(ctx)?.keys || [f.key];
  const isChanged = (f) => keysOf(f).some((k) => k in modelDraft);
  const revert = (f) => editModel(Object.fromEntries(keysOf(f).map((k) => [k, undefined])));
  const rowsOf = (t) => (t.keys || []).map((k) => fields.find((f) => f.key === k)).filter(Boolean);
  const tabs = MODEL_TABS.filter((t) => rowsOf(t).length);
  const options = tabs.map((t) => ({ value: t.id, label: t.label, count: rowsOf(t).filter(isChanged).length || undefined }));
  if (!llama) options.push({ value: "files", label: "Dosyalar" });
  const shown = options.some((o) => o.value === tab) ? tab : options[0].value;
  const rows = rowsOf(tabs.find((t) => t.id === shown) || {});
  const changes = Object.keys(modelDraft).length;
  const running = isRunning(selectedModel);
  const needsRestart = Boolean(restartFor) && restartFor === modelKey(selectedModel);
  const saving = isBusy("saveModel");

  const describe = (f) => {
    if (f.key === "compaction_threshold") return `Sohbet en geç %${modelForm.compaction_threshold} dolunca model eski mesajları özetler ve kaldığı yerden sürer. Mesajlar silinmez.`;
    if (f.key === "strata_vision" && profile && !profile.has_vision_mmproj) return "Bu modelin görsel dosyası yok. Dosyalar sekmesinden ekleyebilirsin.";
    return typeof f.desc === "function" ? f.desc(modelForm, ctx) : f.desc;
  };
  const editField = (patch) => editModel("compaction_threshold" in patch ? { compaction_threshold: String(percentOf(patch.compaction_threshold)) } : patch);

  return (
    <>
      <PageActions>
        <select className="ui-input w-[350px] max-w-full" aria-label="Ayarları gösterilen model" value={modelKey(selectedModel)} onChange={(e) => selectModel(models.find((m) => modelKey(m) === e.target.value))}>
          {models.map((m) => (
            <option key={modelKey(m)} value={modelKey(m)}>{modelTitle(m)}{m.quant ? `, ${m.quant}` : ""}{drafts[modelKey(m)] ? " (kaydedilmedi)" : ""}</option>
          ))}
        </select>
      </PageActions>
      <div className="flex flex-col gap-7 flex-1">
        <Tabs value={shown} onChange={setTab} options={options} label="Model ayarları" />

        {!ready && (
          <Row
            title="Bu modelin profili yok"
            desc="Ayarları değiştirebilmek için önce model dosyalarının tanınması gerekiyor."
            right={<Button size="md" variant="primary" disabled={!selectedModel.path} onClick={() => go("models#model-add", selectedModel.path)}>Dosyaları tara</Button>}
          />
        )}

        {shown === "files" ? (
          <ModelFiles {...{ model: selectedModel, profile, hasProfile, running, form: modelForm, port: engine.port, toast }} onSaved={async () => { await props.onReloadModels?.(); props.onRefreshStatus?.(); }} />
        ) : (
          <div className="st-list">
            {shown === "sampling" && (
              <SettingRow id="preset" title="Hazır üslup" desc="Kod yazarken düşük sıcaklık, sohbette dengeli olan iyi sonuç verir.">
                <PillGroup label="Hızlı örnekleme profili" value={presetOf(modelForm)} disabled={!ready} onChange={(id) => editModel(SAMPLING_PRESETS.find((x) => x.id === id).set)} options={SAMPLING_PRESETS.map((x) => ({ value: x.id, label: x.label, title: x.desc }))} />
              </SettingRow>
            )}
            {shown === "general" && profile?.fastest && (
              <SettingRow id="fastest" title="En hızlı ayarlar" desc="Okumayı ve yazmayı en hızlı yapan, ölçülmüş değerler. Context uzunluğu ve yanıt üslubu değişmez.">
                <Button size="md" variant="secondary" disabled={!ready || isFastest(modelForm, profile.fastest)} onClick={() => editModel(profile.fastest)}>
                  {isFastest(modelForm, profile.fastest) ? "Kullanılıyor" : "Uygula"}
                </Button>
              </SettingRow>
            )}
            {rows.map((f) => (
              <SettingRow key={f.key} id={f.key} title={settingTitle(f)} desc={describe(f)} changed={isChanged(f)} onRevert={() => revert(f)}>
                <FieldControl field={f} form={modelForm} ctx={ctx} edit={editField} disabled={!ready} />
              </SettingRow>
            ))}
          </div>
        )}
        {shown === "memory" && !llama && <SsdRows toast={toast} />}
      </div>

      {(changes > 0 || needsRestart) && (
        <div className="st-save" role="status">
          {changes > 0 ? (
            <>
              <span>Kaydedilmemiş değişiklik var</span>
              <Button size="md" variant="ghost" disabled={saving} onClick={discardModelEdits}>Geri al</Button>
              <Button size="md" variant="secondary" disabled={saving || !ready} onClick={() => saveModelConfig(false)}>Kaydet</Button>
              <Button size="md" variant="primary" disabled={saving || !ready || !startable} onClick={() => saveModelConfig(true)}>
                <Play className="w-4 h-4 fill-current" /> {engine.up && !running ? "Kaydet ve bu modele geç" : engine.up ? "Kaydet ve yeniden başlat" : "Kaydet ve başlat"}
              </Button>
            </>
          ) : (
            <>
              <span>Kaydedildi. Model yeniden başlayınca geçerli olur.</span>
              <Button size="md" variant="ghost" onClick={() => setRestartFor("")}>Sonra</Button>
              <Button size="md" variant="primary" disabled={isBusy("engine") || !startable} onClick={() => engineAction("restart", selectedModel)}>
                <RotateCcw className="w-4 h-4" /> Şimdi yeniden başlat
              </Button>
            </>
          )}
        </div>
      )}
    </>
  );
}
