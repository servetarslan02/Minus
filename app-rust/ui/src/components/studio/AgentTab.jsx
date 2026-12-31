import React, { useCallback, useEffect, useMemo, useState } from "react";
import { AlertTriangle, CheckCircle2, FileCode2, Save } from "lucide-react";
import { Badge, Button, SegmentedControl } from "../ui.jsx";

const FILE_META = {
  kurallar: {
    file: "kurallar.md",
    desc: "Asistanın nasıl konuşacağını, nelere dikkat edeceğini ve davranış kurallarını belirle",
    lang: "Markdown",
  },
  yaml: {
    file: "qwen4.yaml",
    desc: "Asistan profillerini, varsayılan model ayarlarını ve kullanabileceği araç gruplarını düzenle",
    lang: "YAML",
  },
  browser: {
    file: "tarayici-ayar.json",
    desc: "Yerleşik tarayıcının oturum, bekleme süresi ve otomatik işlem ayarlarını düzenle",
    lang: "JSON",
  },
};

export default function AgentTab({
  kurallar,
  setKurallar,
  yamlRaw,
  setYamlRaw,
  tarayiciAyar,
  setTarayiciAyar,
  saveConfig,
  isBusy,
}) {
  const [agentSub, setAgentSub] = useState("kurallar");

  const currentVal =
    agentSub === "kurallar" ? kurallar : agentSub === "yaml" ? yamlRaw : tarayiciAyar;

  const setCurrentVal = (val) => {
    if (agentSub === "kurallar") setKurallar(val);
    else if (agentSub === "yaml") setYamlRaw(val);
    else setTarayiciAyar(val);
  };

  const jsonValid = useMemo(() => {
    if (agentSub !== "browser") return true;
    try {
      JSON.parse(tarayiciAyar || "{}");
      return true;
    } catch {
      return false;
    }
  }, [agentSub, tarayiciAyar]);

  const handleSave = useCallback(() => {
    if (isBusy("saveConfig") || !jsonValid) return;
    if (agentSub === "kurallar") saveConfig({ kurallar }, "kurallar.md");
    else if (agentSub === "yaml") saveConfig({ yaml_raw: yamlRaw }, "qwen4.yaml");
    else saveConfig({ tarayici_ayar: tarayiciAyar }, "tarayici-ayar.json");
  }, [agentSub, isBusy, jsonValid, kurallar, saveConfig, tarayiciAyar, yamlRaw]);

  useEffect(() => {
    const onKey = (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        handleSave();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [handleSave]);

  const meta = FILE_META[agentSub];
  const lines = (currentVal || "").split("\n").length;
  const chars = (currentVal || "").length;

  return (
    <div className="h-full min-h-0 flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
        <SegmentedControl
          value={agentSub}
          onChange={setAgentSub}
          options={[
            { value: "kurallar", label: "kurallar.md" },
            { value: "yaml", label: "qwen4.yaml" },
            { value: "browser", label: "tarayici-ayar.json" },
          ]}
        />
        <Button
          variant="primary"
          size="sm"
          className="!h-8 !rounded-xl"
          disabled={isBusy("saveConfig") || !jsonValid}
          onClick={handleSave}
        >
          <Save className="w-3.5 h-3.5" />
          {isBusy("saveConfig") ? "Kaydediliyor…" : "Kaydet"}
        </Button>
      </div>

      <div className="flex-1 min-h-0 flex flex-col rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
        <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
              <FileCode2 className="w-4 h-4" />
            </span>
            <div className="min-w-0">
              <div className="font-mono text-[13px] font-semibold leading-tight truncate">
                {meta.file}
              </div>
              <div className="hidden @md:block text-[11px] text-[var(--text-muted)] leading-tight truncate mt-0.5">
                {meta.desc}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            {agentSub === "kurallar" && chars > 8000 && (
              <Badge tone="warning">
                <span className="inline-flex items-center gap-1">
                  <AlertTriangle className="w-3 h-3" /> 8.000 karakter sınırı aşıldı
                </span>
              </Badge>
            )}
            {agentSub === "browser" && (
              <Badge tone={jsonValid ? "success" : "danger"}>
                {jsonValid ? (
                  <span className="inline-flex items-center gap-1">
                    <CheckCircle2 className="w-3 h-3" /> Geçerli JSON
                  </span>
                ) : (
                  <span className="inline-flex items-center gap-1">
                    <AlertTriangle className="w-3 h-3" /> JSON Hatası
                  </span>
                )}
              </Badge>
            )}
            <Badge tone="neutral">{meta.lang}</Badge>
          </div>
        </div>

        <div className="p-4 flex-1 min-h-0 flex flex-col">
          <textarea
            value={currentVal}
            onChange={(e) => setCurrentVal(e.target.value)}
            spellCheck={false}
            className="flex-1 min-h-0 h-full w-full font-mono text-[12.5px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-4 outline-none focus:border-[var(--accent-border)] focus:shadow-[0_0_0_3px_var(--accent-soft)] transition resize-none"
          />
        </div>

        <div className="h-9 px-4 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-3 text-[11px] font-mono text-[var(--text-muted)] shrink-0">
          <span className="tabular">
            {lines.toLocaleString("tr-TR")} satır · {chars.toLocaleString("tr-TR")} karakter
          </span>
          <span className="flex items-center gap-2">
            <span>UTF-8</span>
            <span className="px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
              Ctrl+S
            </span>
          </span>
        </div>
      </div>
    </div>
  );
}
