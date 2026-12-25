import React, { useMemo, useState } from "react";
import { motion } from "framer-motion";
import { AlertTriangle, CheckCircle2, FileCode2, Save } from "lucide-react";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";

const FILE_META = {
  kurallar: {
    file: "kurallar.md",
    desc: "Minus sistem talimatları ve davranış kuralları",
    lang: "Markdown",
  },
  yaml: {
    file: "qwen-kod.yaml",
    desc: "Ajan profilleri, model varsayılanları ve araç grupları",
    lang: "YAML",
  },
  browser: {
    file: "tarayici-ayar.json",
    desc: "Tarayıcı oturumu, zaman aşımı ve otomasyon ayarları",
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

  const meta = FILE_META[agentSub];
  const lines = (currentVal || "").split("\n").length;
  const chars = (currentVal || "").length;

  return (
    <div className="h-full min-h-0 flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SegmentedControl
          value={agentSub}
          onChange={setAgentSub}
          options={[
            { value: "kurallar", label: "kurallar.md" },
            { value: "yaml", label: "qwen-kod.yaml" },
            { value: "browser", label: "tarayici-ayar.json" },
          ]}
        />
        <Button
          variant="primary"
          size="sm"
          disabled={isBusy("saveConfig") || !jsonValid}
          onClick={() => {
            if (agentSub === "kurallar") saveConfig({ kurallar }, "kurallar.md");
            else if (agentSub === "yaml") saveConfig({ yaml_raw: yamlRaw }, "qwen-kod.yaml");
            else saveConfig({ tarayici_ayar: tarayiciAyar }, "tarayici-ayar.json");
          }}
        >
          <Save className="w-3.5 h-3.5" />
          {isBusy("saveConfig") ? "Kaydediliyor…" : "Kaydet"}
        </Button>
      </div>

      <div className="flex-1 min-h-0 flex flex-col rounded-xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
        <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex flex-wrap items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <FileCode2 className="w-3.5 h-3.5 text-[var(--accent-text)] shrink-0" />
            <span className="font-mono text-xs font-semibold truncate">{meta.file}</span>
            <span className="hidden sm:inline text-[11px] text-[var(--text-muted)] truncate">
              · {meta.desc}
            </span>
          </div>
          <div className="flex items-center gap-2 shrink-0">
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
            <span className="text-[10.5px] font-mono text-[var(--text-muted)] tabular">
              {lines} satır · {chars.toLocaleString("tr-TR")} kar.
            </span>
          </div>
        </div>
        <div className="p-3 flex-1 min-h-0 flex flex-col">
          <textarea
            value={currentVal}
            onChange={(e) => setCurrentVal(e.target.value)}
            spellCheck={false}
            className="flex-1 min-h-0 h-full w-full font-mono text-[12.5px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-4 outline-none focus:border-[var(--accent-border)] resize-none"
          />
        </div>
      </div>
    </div>
  );
}
