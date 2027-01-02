import React, { useEffect, useMemo, useState } from "react";
import { Copy, Wrench } from "lucide-react";
import { api } from "../../../api.js";
import { copyText } from "../../../utils/files/clipboard.js";
import { Button } from "../../common/ui.jsx";
import { PillGroup } from "../common/SettingControls.jsx";
import { EmptyState, IconButton, Nothing, Row, SearchInput, Tag } from "../common/StudioPrimitives.jsx";
import ToolForm from "./ToolForm.jsx";
import { OWN_TOOLS } from "../../../utils/chat/ownTools.js";

const nameOf = (t) => t?.name || "";
const nsOf = (t) => t?.ns || "";
const descOf = (t) => OWN_TOOLS[nameOf(t)] || t?.description || "";
const GROUPS = { core: "Minus'un kendi araçları", memory: "Hafıza", notes: "Notlar" };
const ORDER = ["core", "memory", "notes"];

export default function ToolsPage({ toolsData, toolsNs, setToolsNs, toolsQ, setToolsQ, selectedTool, setSelectedTool, toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut, runTool, isBusy, toast }) {
  const [health, setHealth] = useState({});
  const [mode, setMode] = useState("form");
  const tools = toolsData?.tools;

  useEffect(() => {
    let alive = true;
    api("/api/tools/health")
      .then((r) => alive && setHealth(Object.fromEntries((r?.items || []).filter((x) => x?.tool_name).map((x) => [String(x.tool_name).toLowerCase(), x]))))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [toolsData]);

  const groups = useMemo(() => {
    const by = new Map();
    for (const t of tools || []) by.set(nsOf(t), [...(by.get(nsOf(t)) || []), t]);
    const rank = (ns) => (ORDER.indexOf(ns) + 1 || 99);
    return [...by].sort(([a], [b]) => rank(a) - rank(b) || a.localeCompare(b));
  }, [tools]);

  const pick = (t) => {
    setSelectedTool(t);
    setToolArgsJson("{}");
    setToolRunOut("");
    setMode("form");
  };
  // Sayfa boş açılmasın: ilk araç seçili gelir.
  useEffect(() => {
    if (selectedTool || !groups.length) return;
    setSelectedTool(groups[0][1][0]);
    setToolArgsJson("{}");
  }, [groups, selectedTool, setSelectedTool, setToolArgsJson]);

  const key = selectedTool ? [nsOf(selectedTool), nameOf(selectedTool)].filter(Boolean).join(".") : "";
  const schema = selectedTool?.inputSchema || {};

  const args = useMemo(() => {
    try {
      const parsed = toolArgsJson.trim() ? JSON.parse(toolArgsJson) : {};
      return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : null;
    } catch {
      return null;
    }
  }, [toolArgsJson]);
  const needs = (k) => (schema.required || []).includes(k);
  const params = Object.entries(schema.properties || {}).sort(([a], [b]) => needs(b) - needs(a));
  const argsValid = args !== null;
  const missing = (schema.required || []).filter((k) => args?.[k] === undefined);
  const stat = health[nameOf(selectedTool).toLowerCase()];

  return (
    <div className="st-split">
      <aside>
        <SearchInput value={toolsQ} onChange={setToolsQ} placeholder="Araç ara" />
        <select className="ui-input" value={toolsNs} onChange={(e) => setToolsNs(e.target.value)} aria-label="Gruba göre süz">
          <option value="">Bütün gruplar</option>
          {(toolsData?.namespaces || []).map((n) => <option key={n.ns} value={n.ns}>{GROUPS[n.ns] || n.ns} ({n.count})</option>)}
        </select>
        <div className="st-scroll">
          {tools && !tools.length && <Nothing>Eşleşen araç yok.</Nothing>}
          {groups.map(([ns, items]) => (
            <section key={ns}>
              <h4 className="st-side-head">{GROUPS[ns] || ns}</h4>
              {items.map((t) => {
                const h = health[nameOf(t).toLowerCase()];
                const poor = h && h.status !== "healthy" && h.status !== "ok" && (h.status === "degraded" || h.status === "warning");
                return (
                  <div key={nameOf(t)} className="st-side" data-active={key === [ns, nameOf(t)].filter(Boolean).join(".") || undefined}>
                    <button type="button" onClick={() => pick(t)}>
                      <strong>{nameOf(t)}</strong>
                      <small title={descOf(t)}>{descOf(t)}</small>
                    </button>
                    {poor && <span data-testid="tool-health-pill" title={`Son çağrıların %${Math.round((h.success_rate || 0) * 100)} kadarı başarılı`} className={`w-[7px] h-[7px] rounded-full shrink-0 ${h.status === "degraded" ? "bg-[var(--danger)]" : "bg-[var(--warning)]"}`} />}
                  </div>
                );
              })}
            </section>
          ))}
        </div>
      </aside>
      <main>
        {selectedTool ? (
          <div className="flex flex-col gap-6 overflow-y-auto pr-2 pb-2">
            <header>
              <h3 className="text-[19px] font-[620] tracking-[-0.012em] break-words">{nameOf(selectedTool)}</h3>
              <p className="mt-1.5 text-[14px] text-[var(--text-secondary)] max-w-[72ch] whitespace-pre-wrap">{descOf(selectedTool)}</p>
              {stat && <p className="mt-2 text-[12.5px] text-[var(--text-muted)] tabular [overflow-wrap:anywhere]">{stat.total_calls} kez çağrıldı, %{Math.round((Number(stat.success_rate) || 0) * 100)} başarılı, ortalama {Math.round(stat.avg_ms || 0)} ms.{stat.last_error ? ` Son hata: ${String(stat.last_error).slice(0, 160)}` : ""}</p>}
            </header>
            {selectedTool.runnable ? (
              <section className="flex flex-col gap-4">
                <div className="flex items-center justify-between gap-3">
                  <h4 className="text-[15px] font-[620]">Dene</h4>
                  <PillGroup label="Nasıl doldurulsun" value={mode} onChange={setMode} options={[{ value: "form", label: "Form" }, { value: "json", label: "JSON" }]} />
                </div>
                {mode === "json" ? (
                  <textarea className="ui-input font-mono min-h-[150px] resize-y" value={toolArgsJson} onChange={(e) => setToolArgsJson(e.target.value)} aria-label="Parametreler (JSON)" aria-invalid={!argsValid} spellCheck={false} />
                ) : args ? (
                  <ToolForm key={key} schema={schema} args={args} onChange={(next) => setToolArgsJson(JSON.stringify(next, null, 2))} />
                ) : (
                  <Nothing>JSON hatalı; önce onu düzelt.</Nothing>
                )}
                <div className="st-acts">
                  <Button size="md" variant="primary" disabled={isBusy("runTool") || !argsValid || missing.length > 0} onClick={runTool}>{isBusy("runTool") ? "Çalışıyor…" : "Aracı çalıştır"}</Button>
                  {!argsValid && <span className="text-[13px] text-[var(--danger-text)]">JSON hatalı.</span>}
                </div>
              </section>
            ) : (
              <section>
                <h4 className="text-[15px] font-[620] mb-1">Aldığı bilgiler</h4>
                <p className="text-[13.5px] text-[var(--text-secondary)] mb-2">Bu aracı yalnızca model sohbet sırasında kullanır; buradan çalıştırılmaz.</p>
                {params.length ? params.map(([k, p]) => (
                  <Row key={k} title={<span className="font-mono text-[13px]">{k}</span>} meta={p.description} right={needs(k) && <Tag>gerekli</Tag>} />
                )) : <Nothing>Bilgi istemiyor.</Nothing>}
              </section>
            )}
            {toolRunOut && (
              <section>
                <div className="flex items-center justify-between mb-2">
                  <h4 className="text-[15px] font-[620]">Sonuç</h4>
                  <IconButton icon={Copy} label="Sonucu kopyala" onClick={async () => (await copyText(toolRunOut)) && toast?.("Sonuç kopyalandı.")} />
                </div>
                <pre className="st-code max-h-[420px]">{toolRunOut}</pre>
              </section>
            )}
          </div>
        ) : (
          <EmptyState icon={Wrench} title="Bir araç seç" desc="Ne işe yaradığını görür ve burada deneyebilirsin." />
        )}
      </main>
    </div>
  );
}
