import React from "react";
import { Button } from "../../common/ui.jsx";
import { useSaveKey } from "../agent/RulesPage.jsx";
import { SettingRow, ToggleSwitch } from "../common/SettingControls.jsx";
import { Row, Section, Tag } from "../common/StudioPrimitives.jsx";

const waitText = (secs) => (secs >= 90 ? `${Math.round(secs / 60)} dakika` : `${Math.max(1, Math.round(secs))} saniye`);
const isJson = (text) => {
  try {
    JSON.parse(text || "{}");
    return true;
  } catch {
    return false;
  }
};

export default function WebPage({ switches, tarayiciAyar, setTarayiciAyar, savedConfigRef, saveConfig, isBusy }) {
  const search = switches.state["web-search"];
  const sources = Array.isArray(search?.sources) ? search.sources : [];
  const valid = isJson(tarayiciAyar);
  const changed = tarayiciAyar !== savedConfigRef.current.ayar;
  const canSave = valid && changed && !isBusy("saveConfig");
  const save = () => saveConfig({ tarayici_ayar: tarayiciAyar }, "Tarayıcı ayarı");
  useSaveKey(() => canSave && save());
  return (
    <>
      {search && (
        <Section title="İnternet araması">
          <div className="st-list">
            <SettingRow id="web-search" title="Yedek kaynak kullan" desc="DuckDuckGo yanıt veremezse aradığın söz Exa adlı ikinci siteye gönderilir. Kapalıyken yalnız DuckDuckGo ve anahtarını girdiğin kaynaklar kullanılır.">
              <ToggleSwitch label="Web aramasında yedek kaynak" checked={search.backup_enabled} disabled={switches.saving === "web-search"} onChange={(v) => switches.change("web-search", v)} />
            </SettingRow>
            {sources.map((s) => (
              <Row key={s.id || s.name} title={s.name} meta={s.ready ? undefined : [s.reason, Number(s.retry_secs) > 0 && `${waitText(Number(s.retry_secs))} sonra yeniden denenir`].filter(Boolean).join(", ") || undefined} right={<Tag tone={s.ready ? "on" : "off"}>{s.ready ? "Hazır" : "Hazır değil"}</Tag>} />
            ))}
          </div>
        </Section>
      )}
      <Section title="Tarayıcı ayar dosyası" desc="Asistanın açtığı tarayıcının davranışı. Ne yaptığını bilmiyorsan olduğu gibi bırak." right={<Button size="md" variant="primary" title="Ctrl+S" disabled={!canSave} onClick={save}>{isBusy("saveConfig") ? "Kaydediliyor…" : "Kaydet"}</Button>}>
        <textarea className="ui-input font-mono min-h-[260px] resize-y" value={tarayiciAyar} onChange={(e) => setTarayiciAyar(e.target.value)} spellCheck={false} aria-label="Tarayıcı ayarı (JSON)" aria-invalid={!valid} />
        {!valid && <p className="mt-2 text-[13px] text-[var(--danger-text)]">Yazım hatası var; düzeltmeden kaydedilmez.</p>}
      </Section>
    </>
  );
}
