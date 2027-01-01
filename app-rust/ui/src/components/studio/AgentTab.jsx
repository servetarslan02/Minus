import React, { useEffect, useEffectEvent, useMemo, useState } from "react";
import { Button, Mark } from "../ui.jsx";
import { Choices, Editor, ModuleLink, Notice, Page } from "../settings/kit.jsx";

const RULES_LIMIT = 8000;

/** Kurallar kartı: ilk satırlar görünür, düzenleme kendi penceresinde. */
export function RulesCard({ kurallar, savedConfig }) {
  const lines = kurallar.split("\n").map((l) => l.replace(/^[#>*\-\s]+|[*_`]+/g, "").trim()).filter(Boolean);
  const unsaved = kurallar !== savedConfig.kurallar;
  return (
    <ModuleLink id="rules" sub={lines.length ? `Her sohbette okunur, ${kurallar.length.toLocaleString("tr-TR")} karakter` : "Henüz kural yok"} badge={unsaved && <span className="set-tag" data-tone="warn">Kaydedilmedi</span>}>
      {lines.length > 0 && <div className="set-peek">{lines.slice(0, 4).map((l, i) => <p key={i}>{l}</p>)}</div>}
    </ModuleLink>
  );
}

/** `page`: "rules" davranış kuralları, "files" elle düzenlenen ayar dosyaları. */
export default function AgentTab({ page, kurallar, setKurallar, yamlRaw, setYamlRaw, tarayiciAyar, setTarayiciAyar, savedConfig, saveConfig, isBusy }) {
  const [file, setFile] = useState("yaml");
  const jsonValid = useMemo(() => {
    try {
      JSON.parse(tarayiciAyar || "{}");
      return true;
    } catch {
      return false;
    }
  }, [tarayiciAyar]);
  const docs = {
    rules: { name: "kurallar.md", value: kurallar, set: setKurallar, saved: savedConfig.kurallar, save: () => saveConfig({ kurallar }, "kurallar.md") },
    yaml: { name: "qwen4.yaml", value: yamlRaw, set: setYamlRaw, saved: savedConfig.yaml, save: () => saveConfig({ yaml_raw: yamlRaw }, "qwen4.yaml") },
    browser: { name: "tarayici-ayar.json", value: tarayiciAyar, set: setTarayiciAyar, saved: savedConfig.ayar, save: () => saveConfig({ tarayici_ayar: tarayiciAyar }, "tarayici-ayar.json") },
  };
  const doc = docs[page === "rules" ? "rules" : file];
  const changed = doc.value !== doc.saved;
  const broken = doc === docs.browser && !jsonValid;
  const canSave = changed && !broken && !isBusy("saveConfig");
  const onKey = useEffectEvent((e) => {
    if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "s") return;
    e.preventDefault();
    if (canSave) doc.save();
  });
  useEffect(() => {
    const listen = (e) => onKey(e);
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  }, []);

  const save = (
    <>
      {changed && <Button variant="ghost" onClick={() => doc.set(doc.saved)}>Geri al</Button>}
      <Button variant="primary" disabled={!canSave} title="Kaydet (Ctrl+S)" onClick={doc.save}>{isBusy("saveConfig") ? "Kaydediliyor" : "Kaydet"}</Button>
    </>
  );
  const editor = (
    <div className="set-frame set-frame-tall" data-setting={page === "rules" ? "rules" : "config-files"}>
      <Editor value={doc.value} onChange={doc.set} label={doc.name} footer={<span className="flex items-center gap-2">{changed ? <><Mark state="wait" /> Kaydedilmedi</> : "Kaydedildi"}</span>} />
    </div>
  );
  if (page === "rules") {
    return (
      <Page desc="Asistanın nasıl konuşacağı ve nelere dikkat edeceği. Her sohbette okunur." actions={save}>
        {kurallar.length > RULES_LIMIT && <Notice tone="warn">Kurallar {RULES_LIMIT.toLocaleString("tr-TR")} karakteri geçti. Uzun kurallar her mesajda yer tutar.</Notice>}
        {editor}
      </Page>
    );
  }
  return (
    <Page desc="Ayarların dosya hâli. Öteki sayfalarda olmayan seçenekler için." actions={save}>
      <Choices label="Dosya" value={file} onChange={setFile} options={[{ value: "yaml", label: "qwen4.yaml" }, { value: "browser", label: "tarayici-ayar.json" }]} />
      {broken && <Notice tone="danger">Dosya geçerli JSON değil, bu hâliyle kaydedilemez.</Notice>}
      {editor}
    </Page>
  );
}
