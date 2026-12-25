import ToolsMcpSubTab from "./ToolsMcpSubTab.jsx";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import {
  Check,
  Code2,
  Copy,
  Eraser,
  Globe,
  Play,
  Plus,
  Server,
  Terminal,
  Trash2,
  Wrench,
} from "lucide-react";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { BulkBar, Checkbox, EmptyState, SearchInput } from "./StudioPrimitives.jsx";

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
  deleteMcp,
  bulkDeleteMcps,
  isBusy,
}) {
  const [toolSub, setToolSub] = useState("catalog");
  const [mcpTransport, setMcpTransport] = useState("stdio");
  const [copiedOut, setCopiedOut] = useState(false);
  const copyTimerRef = useRef(null);
  useEffect(() => () => clearTimeout(copyTimerRef.current), []);

  const argsValid = useMemo(() => {
    try {
      if (toolArgsJson.trim()) JSON.parse(toolArgsJson);
      return true;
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
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SegmentedControl
          value={toolSub}
          onChange={setToolSub}
          options={[
            { value: "catalog", label: `Araç Kataloğu (${(toolsData?.tools || []).length})` },
            { value: "mcp", label: `MCP Sunucuları (${mcps.length})` },
          ]}
        />
        {toolSub === "catalog" && (
          <SearchInput
            value={toolsQ}
            onChange={setToolsQ}
            placeholder="Araç adı veya açıklama ara…"
            className="w-60"
          />
        )}
      </div>

      {toolSub === "catalog" ? (
        <div className="flex-1 min-h-0 flex flex-col gap-2.5">
          {/* Horizontal Namespace Pill Filter */}
          {namespaces.length > 0 && (
            <div className="flex items-center gap-1.5 overflow-x-auto pb-1 shrink-0">
              <button
                type="button"
                onClick={() => setToolsNs("")}
                className={`px-2.5 py-1 rounded-lg text-[11px] font-medium border whitespace-nowrap transition cursor-pointer ${
                  !toolsNs
                    ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                    : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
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
                    className={`px-2.5 py-1 rounded-lg text-[11px] font-mono border whitespace-nowrap transition cursor-pointer ${
                      active
                        ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                        : "bg-[var(--bg-surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    {ns.key}
                    {ns.count !== undefined && (
                      <span className="ml-1 opacity-65">{ns.count}</span>
                    )}
                  </button>
                );
              })}
            </div>
          )}

          {/* Unified Framed Master-Detail Tool Workbench */}
          <div className="flex-1 min-h-0 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden grid grid-cols-1 lg:grid-cols-12">
            {/* Left List */}
            <div className="lg:col-span-5 min-h-0 border-b lg:border-b-0 lg:border-r border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40 overflow-y-auto divide-y divide-[var(--border-subtle)]">
              {(toolsData?.tools || []).length === 0 ? (
                <div className="p-6">
                  <EmptyState icon={Wrench} title="Eşleşen araç bulunamadı" />
                </div>
              ) : (
                (toolsData?.tools || []).map((t, idx) => {
                  const tName = t?.name || t?.ad || `arac-${idx}`;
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
                        <span className="font-mono text-[11.5px] font-semibold truncate">{tName}</span>
                        {tNs && (
                          <span className="px-1.5 py-0.5 rounded text-[9.5px] font-mono bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[var(--text-muted)] shrink-0">
                            {tNs}
                          </span>
                        )}
                      </div>
                      {tDesc && (
                        <div className="text-[11px] text-[var(--text-muted)] mt-0.5 line-clamp-1">
                          {tDesc}
                        </div>
                      )}
                    </button>
                  );
                })
              )}
            </div>

            {/* Right Playground */}
            <div className="lg:col-span-7 flex flex-col">
              {selectedTool ? (
                <>
                  <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/35 flex items-start justify-between gap-3">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="font-mono text-[13px] font-semibold truncate">
                          {selectedTool.name || selectedTool.ad}
                        </span>
                        {(selectedTool.ns || selectedTool.namespace) && (
                          <Badge tone="accent">{selectedTool.ns || selectedTool.namespace}</Badge>
                        )}
                      </div>
                      <p className="text-[11px] text-[var(--text-muted)] mt-1 leading-relaxed">
                        {selectedTool.description || selectedTool.aciklama || selectedTool.baslik}
                      </p>
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <Button
                        size="xs"
                        variant="secondary"
                        disabled={isBusy("toolSchema")}
                        onClick={fetchSelectedToolSchema}
                      >
                        <Code2 className="w-3 h-3" />
                        Şema Doldur
                      </Button>
                      <Button
                        size="xs"
                        variant="primary"
                        disabled={isBusy("runTool") || !argsValid}
                        onClick={runTool}
                      >
                        <Play className="w-3 h-3 fill-current" />
                        {isBusy("runTool") ? "Çalışıyor…" : "Çalıştır"}
                      </Button>
                    </div>
                  </div>

                  <div className="p-5 space-y-4 flex-1 flex flex-col">
                    <div className="space-y-1.5">
                      <div className="flex items-center justify-between text-[11px]">
                        <span className="font-medium text-[var(--text-secondary)]">
                          Girdi Parametreleri (JSON)
                        </span>
                        <Badge tone={argsValid ? "success" : "danger"}>
                          {argsValid ? "Geçerli JSON" : "Sözdizimi Hatası"}
                        </Badge>
                      </div>
                      <textarea
                        value={toolArgsJson}
                        onChange={(e) => setToolArgsJson(e.target.value)}
                        rows={6}
                        spellCheck={false}
                        className="w-full font-mono text-xs leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-3.5 outline-none focus:border-[var(--accent-border)]"
                      />
                    </div>

                    <div className="space-y-1.5 flex-1 flex flex-col">
                      <div className="flex items-center justify-between">
                        <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                          Yanıt Çıktısı
                        </span>
                        {toolRunOut && (
                          <div className="flex items-center gap-1">
                            <button
                              type="button"
                              onClick={copyOut}
                              className="px-2 py-0.5 rounded-md text-[10.5px] inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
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
                              className="px-2 py-0.5 rounded-md text-[10.5px] inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
                            >
                              <Eraser className="w-3 h-3" />
                              Temizle
                            </button>
                          </div>
                        )}
                      </div>
                      <pre className="flex-1 font-mono text-[11px] leading-relaxed bg-[var(--bg-code)] border border-[var(--border)] rounded-xl p-3.5 min-h-[150px] max-h-[230px] overflow-y-auto whitespace-pre-wrap break-words text-[var(--text-primary)]">
                        {toolRunOut || "Aracı çalıştırdığında veya 'Şema Doldur' dediğinde çıktı burada görünür."}
                      </pre>
                    </div>
                  </div>
                </>
              ) : (
                <div className="p-8 flex-1 flex items-center justify-center">
                  <EmptyState
                    icon={Play}
                    title="Test etmek için bir araç seç"
                    desc="Sol listeden bir araç seç, 'Şema Doldur' ile parametreleri otomatik oluştur ve tek tıkla çalıştır."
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
          saveMcp={saveMcp} deleteMcp={deleteMcp} bulkDeleteMcps={bulkDeleteMcps}
          isBusy={isBusy}
        />
      )}
    </div>
  );
}
