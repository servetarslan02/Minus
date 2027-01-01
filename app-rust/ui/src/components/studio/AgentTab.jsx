import React, { useEffect, useEffectEvent, useMemo, useState } from "react";
import { Button } from "../ui.jsx";
import { Choices, Editor, Mark, Notice, Page } from "../settings/kit.jsx";
import V4AutomationTab from "../v4/V4AutomationTab.jsx";

const RULES_LIMIT = 8000;

/** `page`: "rules" davranış kuralları, "files" elle düzenlenen ayar dosyaları. */
export default function AgentTab({ page, kurallar, setKurallar, yamlRaw, setYamlRaw, tarayiciAyar, setTarayiciAyar, savedConfig, saveConfig, isBusy, toast }) {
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
    <div className="set-frame min-h-[260px]" data-setting={page === "rules" ? "rules" : "config-files"}>
      <Editor value={doc.value} onChange={doc.set} label={doc.name} footer={<span className="flex items-center gap-2">{changed ? <><Mark state="wait" /> Kaydedilmedi</> : "Kaydedildi"}</span>} />
    </div>
  );
  if (page === "rules") {
    return (
      <Page wide title="Kurallar" desc="Asistanın nasıl konuşacağı ve nelere dikkat edeceği. Her sohbette okunur." actions={save}>
        {kurallar.length > RULES_LIMIT && <Notice tone="warn">Kurallar {RULES_LIMIT.toLocaleString("tr-TR")} karakteri geçti. Uzun kurallar her mesajda yer tutar.</Notice>}
        {editor}
      </Page>
    );
  }
  return (
    <Page wide title="Ayar dosyaları" desc="Ayarların dosya hâli. Öteki sayfalarda olmayan seçenekler için." actions={save}>
      <Choices label="Dosya" value={file} onChange={setFile} options={[{ value: "yaml", label: "qwen4.yaml" }, { value: "browser", label: "tarayici-ayar.json" }]} />
      {broken && <Notice tone="danger">Dosya geçerli JSON değil, bu hâliyle kaydedilemez.</Notice>}
      {editor}
      <V4AutomationTab part="git" toast={toast} />
    </Page>
  );
}
