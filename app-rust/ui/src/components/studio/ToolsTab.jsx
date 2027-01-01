import React, { useEffect, useMemo, useState } from "react";
import { api } from "../../api.js";
import { Button, Mark } from "../ui.jsx";
import { Empty, Field, ListItem, Output, Page, Split } from "../settings/kit.jsx";
import V4AutomationTab from "../v4/V4AutomationTab.jsx";
import { SearchInput } from "./StudioPrimitives.jsx";
import ToolsMcpSubTab from "./ToolsMcpSubTab.jsx";

const toolName = (t) => String(t?.name || t?.ad || "");
const toolNs = (t) => String(t?.namespace || t?.ns || "");
const toolDesc = (t) => t?.description || t?.aciklama || t?.baslik || "";

export default function ToolsTab({
  toolsData,
  toolsNs,
  setToolsNs,
  toolsQ,
  setToolsQ,
  selectedTool,
  setSelectedTool,
  toolArgsJson,
  setToolArgsJson,
  toolRunOut,
  setToolRunOut,
  runTool,
  fetchSelectedToolSchema,
  mcps,
  selectedMcps,
  setSelectedMcps,
  mcpForm,
  setMcpForm,
  saveMcp,
  toggleMcpEnabled,
  deleteMcp,
  bulkDeleteMcps,
  isBusy,
  toast,
  page,
  onReload,
}) {
  const [mcpTransport, setMcpTransport] = useState("stdio");
  const [healthByName, setHealthByName] = useState({});

  useEffect(() => {
    let alive = true;
    api("/api/tools/health")
      .then((r) => {
        if (!alive || !Array.isArray(r?.items)) return;
        const map = {};
        r.items.forEach((it) => {
          if (it?.tool_name) map[String(it.tool_name).toLowerCase()] = it;
        });
        setHealthByName(map);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [toolsData]);

  const argsValid = useMemo(() => {
    try {
      if (!toolArgsJson.trim()) return true;
      const parsed = JSON.parse(toolArgsJson);
      return Boolean(parsed && typeof parsed === "object" && !Array.isArray(parsed));
    } catch {
      return false;
    }
  }, [toolArgsJson]);

  const namespaces = useMemo(() => {
    return (toolsData?.namespaces || [])
      .map((nsItem) => ({
        key: typeof nsItem === "string" ? nsItem : nsItem?.ns || nsItem?.name || "",
        count: typeof nsItem === "object" ? nsItem?.count : undefined,
      }))
      .filter((x) => x.key);
  }, [toolsData]);

  const toolsList = toolsData?.tools || [];

  if (page === "mcp") {
    return (
      <Page title="MCP sunucuları" desc="Asistana dışarıdan araç ekleyen programlar.">
        <ToolsMcpSubTab
          mcps={mcps} selectedMcps={selectedMcps} setSelectedMcps={setSelectedMcps}
          mcpForm={mcpForm} setMcpForm={setMcpForm}
          mcpTransport={mcpTransport} setMcpTransport={setMcpTransport}
          saveMcp={saveMcp} toggleMcpEnabled={toggleMcpEnabled} deleteMcp={deleteMcp} bulkDeleteMcps={bulkDeleteMcps}
          isBusy={isBusy}
          toast={toast}
        />
        <V4AutomationTab part="import" toast={toast} onStatusChange={onReload} />
      </Page>
    );
  }
  const same = (a, b) => toolName(a) === toolName(b) && toolNs(a) === toolNs(b);
  return (
    <Page wide title="Araçlar" desc="MCP sunucularından gelen araçlar. Birini seçip burada deneyebilirsin.">
      <div className="contents" data-setting="tools">
        <Split
          listHead={
            <>
              <SearchInput value={toolsQ} onChange={setToolsQ} placeholder="Araç ara" className="flex-1" />
              <select aria-label="Grup" value={toolsNs} onChange={(e) => setToolsNs(e.target.value)} className="ui-input !h-8 !w-28 !py-0">
                <option value="">Tümü</option>
                {namespaces.map((ns) => <option key={ns.key} value={ns.key}>{ns.key}{ns.count !== undefined ? ` (${ns.count})` : ""}</option>)}
              </select>
            </>
          }
          list={
            toolsList.length === 0 ? (
              <Empty title={!toolsData ? "Araçlar okunuyor" : toolsQ || toolsNs ? "Eşleşen araç yok" : "Henüz araç yok"} desc={toolsData && !toolsQ && !toolsNs && "Bir MCP sunucusu bağlanınca araçları burada listelenir."} />
            ) : (
              toolsList.map((t, idx) => {
                const health = healthByName[toolName(t).toLowerCase()];
                const pct = Math.round((Number(health?.success_rate) || 0) * 100);
                return (
                  <ListItem
                    key={`${toolNs(t)}-${toolName(t)}-${idx}`}
                    active={same(selectedTool, t)}
                    title={toolName(t)}
                    desc={toolDesc(t)}
                    onClick={() => {
                      setSelectedTool(t);
                      setToolArgsJson("{}");
                      setToolRunOut("");
                    }}
                    tail={health && <span data-testid="tool-health-pill"><Mark state={health.status === "degraded" ? "bad" : health.status === "warning" ? "wait" : "on"} label={`${health.total_calls} çağrının %${pct} kadarı başarılı, ortalama ${Math.round(health.avg_ms || 0)} ms${health.last_error ? `. Son hata: ${health.last_error}` : ""}`} /></span>}
                  />
                );
              })
            )
          }
        >
          {selectedTool ? (
            <>
              <div className="set-split-bar">
                <strong className="min-w-0 flex-1 truncate font-medium">{toolName(selectedTool)}</strong>
                <Button disabled={isBusy("toolSchema")} onClick={fetchSelectedToolSchema}>Örnekle doldur</Button>
                <Button variant="primary" disabled={isBusy("runTool") || !argsValid} onClick={runTool}>{isBusy("runTool") ? "Çalışıyor" : "Çalıştır"}</Button>
              </div>
              <div className="set-split-body">
                {toolDesc(selectedTool) && <p className="max-w-[75ch] leading-5 text-[var(--text-secondary)]">{toolDesc(selectedTool)}</p>}
                <Field label="Parametreler (JSON)" hint={argsValid ? "" : "Geçerli bir JSON nesnesi değil."}>
                  <textarea value={toolArgsJson} onChange={(e) => setToolArgsJson(e.target.value)} rows={7} spellCheck={false} aria-invalid={!argsValid} className="ui-input font-mono !text-[12.5px]" />
                </Field>
                <Output text={toolRunOut} placeholder="Sonuç burada görünür." label="Sonuç" className="flex-1" />
              </div>
            </>
          ) : (
            <Empty title="Denemek için bir araç seç" />
          )}
        </Split>
      </div>
    </Page>
  );
}
