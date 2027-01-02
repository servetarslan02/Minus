import React, { useEffect, useEffectEvent, useState } from "react";
import { Button } from "../../common/ui.jsx";
import { PageActions, Tabs } from "../common/StudioPrimitives.jsx";
import { SettingRow, ToggleSwitch } from "../common/SettingControls.jsx";

/** Ctrl+S ile kaydetme. */
export function useSaveKey(save) {
  const run = useEffectEvent(save);
  useEffect(() => {
    const onKey = (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "s") return;
      e.preventDefault();
      run();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}

const LIMIT = 8000;

export default function RulesPage({ place, switches, kurallar, setKurallar, yamlRaw, setYamlRaw, savedConfigRef, saveConfig, isBusy }) {
  const [tab, setTab] = useState(place.sub === "profiles" ? "profiles" : "rules");
  const rules = tab === "rules";
  const text = (rules ? kurallar : yamlRaw) || "";
  const saving = isBusy("saveConfig");
  const changed = text !== (rules ? savedConfigRef.current.kurallar : savedConfigRef.current.yaml);
  const save = () => changed && !saving && (rules ? saveConfig({ kurallar }, "kurallar.md") : saveConfig({ yaml_raw: yamlRaw }, "qwen4.yaml"));
  useSaveKey(save);
  const review = switches.state["self-review"];
  return (
    <>
      <PageActions><Button size="md" variant="primary" disabled={saving || !changed} title="Ctrl+S" onClick={save}>{saving ? "Kaydediliyor…" : "Kaydet"}</Button></PageActions>
      <div className="flex flex-col gap-5">
        <Tabs value={tab} onChange={setTab} label="Kurallar" options={[{ value: "rules", label: "Davranış kuralları" }, { value: "profiles", label: "Çalışma profilleri" }]} />
        <p className="text-[var(--text-secondary)]">
          {rules ? "Her satır asistana bir talimattır: nasıl konuşacağı, neye dikkat edeceği, neyi yapmayacağı." : "Modelin varsayılan değerleri ve araç grupları (qwen4.yaml). Bilmediğin satırı değiştirme."}
        </p>
        <textarea className={`ui-input w-full min-h-[46vh] resize-y ${rules ? "!text-[14px]" : "font-mono !text-[13px]"}`} value={text} onChange={(e) => (rules ? setKurallar : setYamlRaw)(e.target.value)} spellCheck={false} aria-label={rules ? "Davranış kuralları" : "Çalışma profilleri"} />
        <p className={`-mt-2 text-[12.5px] tabular ${rules && text.length > LIMIT ? "text-[var(--warning-text)]" : "text-[var(--text-muted)]"}`}>
          {text.length.toLocaleString("tr-TR")} karakter{rules && text.length > LIMIT ? `. ${LIMIT.toLocaleString("tr-TR")} karakteri geçti; uzun kurallar modeli yavaşlatır, kısaltmayı dene.` : ""}
        </p>
      </div>
      {review && (
        <div className="st-list">
          <SettingRow id="self-review" title="Büyük işleri bitirmeden dene" desc="Gerçek kod işlerinde model, teslim etmeden önce yaptığını kendi dener ve bulduğu hatayı düzeltir. Yanıt biraz daha geç biter; sohbette ve küçük işlerde çalışmaz.">
            <ToggleSwitch label="Büyük işleri bitirmeden dene" checked={review.enabled} disabled={switches.saving === "self-review"} onChange={(v) => switches.change("self-review", v)} />
          </SettingRow>
        </div>
      )}
    </>
  );
}
