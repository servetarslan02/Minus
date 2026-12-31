import ToolsMcpSubTab from "./ToolsMcpSubTab.jsx";
import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  Code2,
  Copy,
  Eraser,
  Play,
  Wrench,
} from "lucide-react";
import { api } from "../../api.js";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { EmptyState, SearchInput } from "./StudioPrimitives.jsx";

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
}) {
  const [toolSub, setToolSub] = useState("catalog");
  const [mcpTransport, setMcpTransport] = useState("stdio");
  const [copiedOut, setCopiedOut] = useState(false);
  const [healthByName, setHealthByName] = useState({});
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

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

  const copyOut = () => {
    if (!toolRunOut) return;
    navigator.clipboard?.writeText(toolRunOut)?.catch?.(() => {});
    setCopiedOut(true);
    clearTimeout(copyTimerRef.current);
    copyTimerRef.current = setTimeout(() => setCopiedOut(false), 1400);
  };

  return (
    <div className="h-full min-h-0 flex flex-col gap-3">
      {/* Top Switcher Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
        <SegmentedControl
          value={toolSub}
          onChange={setToolSub}
          options={[
            { value: "catalog", label: `Araç Kataloğu (${toolsList.length})` },
            { value: "mcp", label: `MCP Sunucuları (${mcps.length})` },
          ]}
        />
        {toolSub === "catalog" && toolsNs && (
          <div className="flex items-center gap-1.5 text-[11px] text-[var(--text-muted)]">
            <span>Aktif alan:</span>
            <Badge tone="accent">{toolsNs}</Badge>
          </div>
        )}
      </div>

      {toolSub === "catalog" ? (
        <div className="flex-1 min-h-0 flex flex-col gap-2.5">
          {/* Horizontal Namespace Pill Filter */}
          {namespaces.length > 0 && (
            <div className="flex items-center gap-1.5 overflow-x-auto pb-0.5 shrink-0">
              <button
                type="button"
                onClick={() => setToolsNs("")}
                className={`h-7 px-2.5 rounded-lg text-[11.5px] font-medium border whitespace-nowrap inline-flex items-center gap-1.5 transition cursor-pointer ${
                  !toolsNs
                    ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                    : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                }`}
              >
                Tümü
              </button>
              {namespaces.map((ns) => {
                const active = toolsNs === ns.key;
                return (
                  <button
                    key={ns.key}
                    type="button"
                    onClick={() => setToolsNs(active ? "" : ns.key)}
                    className={`h-7 px-2.5 rounded-lg text-[11.5px] font-mono border whitespace-nowrap inline-flex items-center gap-1.5 transition cursor-pointer ${
                      active
                        ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                        : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <span>{ns.key}</span>
                    {ns.count !== undefined && (
                      <span className="text-[10px] tabular opacity-70">{ns.count}</span>
                    )}
                  </button>
                );
              })}
            </div>
          )}

          {/* Unified Framed Master-Detail Tool Workbench */}
          <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 @3xl:grid-cols-12">
            {/* Left List Pane with Aligned 52px Search Header */}
            <div className="@3xl:col-span-5 min-h-0 border-b @3xl:border-b-0 @3xl:border-r border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40 flex flex-col">
              <div className="h-[52px] px-3.5 border-b border-[var(--border-subtle)] flex items-center gap-2 shrink-0">
                <SearchInput
                  value={toolsQ}
                  onChange={setToolsQ}
                  placeholder="Araç adı veya açıklama ara…"
                  className="flex-1 min-w-0"
                />
                <span className="text-[11px] font-mono tabular px-2 py-1 rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-muted)] shrink-0">
                  {toolsList.length}
                </span>
              </div>

              <div className="flex-1 min-h-0 overflow-y-auto divide-y divide-[var(--border-subtle)]">
                {toolsList.length === 0 ? (
                  <div className="p-6">
                    <EmptyState icon={Wrench} title="Eşleşen araç bulunamadı" />
                  </div>
                ) : (
                  toolsList.map((t, idx) => {
                    const tName = t?.name || t?.ad || `tool-${idx}`;
                    const tNs = t?.namespace || t?.ns || "";
                    const tDesc = t?.description || t?.aciklama || t?.baslik || "";
                    const selName = selectedTool?.name || selectedTool?.ad || "";
                    const selNs = selectedTool?.namespace || selectedTool?.ns || "";
                    const active = selName === tName && selNs === tNs;
                    return (
                      <button
                        key={`${tNs}-${tName}-${idx}`}
                        type="button"
                        onClick={() => {
                          setSelectedTool(t);
                          setToolArgsJson("{}");
                          setToolRunOut("");
                        }}
                        className={`cv-row relative w-full text-left px-3.5 py-2.5 transition cursor-pointer ${
                          active ? "bg-[var(--accent-soft)]/70" : "hover:bg-[var(--bg-hover)]/70"
                        }`}
                      >
                        {active && (
                          <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--accent)]" />
                        )}
                        <div className="flex items-center justify-between gap-2">
                          <span className="inline-flex items-center gap-1.5 min-w-0">
                            {(() => {
                              const hm = healthByName[String(tName).toLowerCase()];
                              if (!hm) return null;
                              const dotCls =
                                hm.status === "degraded"
                                  ? "bg-[#f85149]"
                                  : hm.status === "warning"
                                    ? "bg-[#f0b44c]"
                                    : "bg-[#3fb950]";
                              const pct = Math.round((Number(hm.success_rate) || 0) * 100);
                              const tip = `${hm.total_calls} çağrı · %${pct} başarı · ort. ${Math.round(hm.avg_ms || 0)}ms${hm.last_error ? ` · Son hata: ${hm.last_error}` : ""}`;
                              return (
                                <span
                                  data-testid="tool-health-pill"
                                  title={tip}
                                  className="inline-flex items-center gap-1 shrink-0"
                                >
                                  <span className={`w-1.5 h-1.5 rounded-full ${dotCls}`} />
                                  <span className="text-[10px] font-mono tabular text-[var(--text-muted)]">
                                    %{pct} · {Math.round(hm.avg_ms || 0)}ms
                                  </span>
                                </span>
                              );
                            })()}
                            <span className="font-mono text-[12px] font-semibold truncate">{tName}</span>
                          </span>
                          {tNs && (
                            <span className="px-1.5 py-0.5 rounded-md text-[10px] font-mono bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[var(--text-muted)] shrink-0">
                              {tNs}
                            </span>
                          )}
                        </div>
                        {tDesc && (
                          <div className="text-[11px] text-[var(--text-muted)] mt-1 line-clamp-1">
                            {tDesc}
                          </div>
                        )}
                      </button>
                    );
                  })
                )}
              </div>
            </div>

            {/* Right Playground */}
            <div className="@3xl:col-span-7 min-h-0 flex flex-col">
              {selectedTool ? (
                <>
                  <div className="min-h-[52px] px-4 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-center justify-between gap-3 shrink-0">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="font-mono text-[13.5px] font-semibold truncate">
                          {selectedTool.name || selectedTool.ad}
                        </span>
                        {(selectedTool.ns || selectedTool.namespace) && (
                          <Badge tone="accent" className="shrink-0">
                            {selectedTool.ns || selectedTool.namespace}
                          </Badge>
                        )}
                      </div>
                      {(selectedTool.description || selectedTool.aciklama || selectedTool.baslik) && (
                        <p className="text-[11px] text-[var(--text-muted)] mt-0.5 leading-snug line-clamp-2">
                          {selectedTool.description || selectedTool.aciklama || selectedTool.baslik}
                        </p>
                      )}
                    </div>
                    <div className="flex items-center gap-2 shrink-0">
                      <Button
                        size="sm"
                        variant="secondary"
                        className="!h-8 !rounded-xl"
                        disabled={isBusy("toolSchema")}
                        onClick={fetchSelectedToolSchema}
                      >
                        <Code2 className="w-3.5 h-3.5" />
                        Örnek Ayarları Doldur
                      </Button>
                      <Button
                        size="sm"
                        variant="primary"
                        className="!h-8 !rounded-xl"
                        disabled={isBusy("runTool") || !argsValid}
                        onClick={runTool}
                      >
                        <Play className="w-3.5 h-3.5 fill-current" />
                        {isBusy("runTool") ? "Çalışıyor…" : "Çalıştır"}
                      </Button>
                    </div>
                  </div>

                  <div className="flex-1 min-h-0 overflow-y-auto p-4 space-y-3.5 flex flex-col">
                    <div className="space-y-1.5 shrink-0">
                      <div className="flex items-center justify-between text-[11.5px]">
                        <span className="font-medium text-[var(--text-secondary)]">
                          Giriş Ayarları (JSON)
                        </span>
                        <Badge tone={argsValid ? "success" : "danger"}>
                          {argsValid ? "Geçerli" : "Format Hatası"}
                        </Badge>
                      </div>
                      <textarea
                        value={toolArgsJson}
                        onChange={(e) => setToolArgsJson(e.target.value)}
                        rows={6}
                        spellCheck={false}
                        className="w-full font-mono text-[12px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-3.5 outline-none focus:border-[var(--accent-border)] focus:shadow-[0_0_0_3px_var(--accent-soft)] transition resize-y"
                      />
                    </div>

                    <div className="space-y-1.5 flex-1 min-h-0 flex flex-col">
                      <div className="flex items-center justify-between shrink-0">
                        <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                          Yanıt Çıktısı
                        </span>
                        {toolRunOut && (
                          <div className="flex items-center gap-1">
                            <button
                              type="button"
                              onClick={copyOut}
                              className="h-6 px-2 rounded-lg text-[11px] inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
                            >
                              {copiedOut ? (
                                <Check className="w-3 h-3 text-[var(--success-text)]" />
                              ) : (
                                <Copy className="w-3 h-3" />
                              )}
                              Kopyala
                            </button>
                            <button
                              type="button"
                              onClick={() => setToolRunOut("")}
                              className="h-6 px-2 rounded-lg text-[11px] inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
                            >
                              <Eraser className="w-3 h-3" />
                              Temizle
                            </button>
                          </div>
                        )}
                      </div>
                      <pre
                        className={`flex-1 min-h-[160px] font-mono text-[11.5px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-3.5 overflow-y-auto whitespace-pre-wrap break-words ${
                          toolRunOut ? "text-[var(--text-primary)]" : "text-[var(--text-muted)] italic"
                        }`}
                      >
                        {toolRunOut || "Çıktıyı görmek için bir araç çalıştırın veya 'Örnek Ayarları Doldur'a tıklayın."}
                      </pre>
                    </div>
                  </div>
                </>
              ) : (
                <div className="p-8 flex-1 flex items-center justify-center">
                  <EmptyState
                    icon={Play}
                    title="Test etmek için bir araç seçin"
                    desc="Soldaki listeden bir araç seçin, 'Örnek Ayarları Doldur' ile alanları doldurup tek tıkla çalıştırın."
                  />
                </div>
              )}
            </div>
          </div>
        </div>
      ) : (
        /* Redesigned MCP Server Manager */
        <ToolsMcpSubTab
          mcps={mcps} selectedMcps={selectedMcps} setSelectedMcps={setSelectedMcps}
          mcpForm={mcpForm} setMcpForm={setMcpForm}
          mcpTransport={mcpTransport} setMcpTransport={setMcpTransport}
          saveMcp={saveMcp} toggleMcpEnabled={toggleMcpEnabled} deleteMcp={deleteMcp} bulkDeleteMcps={bulkDeleteMcps}
          isBusy={isBusy}
          toast={toast}
        />
      )}
    </div>
  );
}
