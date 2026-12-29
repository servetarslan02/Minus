import React, { useCallback, useEffect, useRef, useState } from "react";
import { Globe, Plus, Power, RotateCw, Server, Terminal, Trash2 } from "lucide-react";
import { getAuthHeaders } from "../../api.js";
import { Badge, Button, SegmentedControl } from "../ui.jsx";
import { BulkBar, Checkbox, EmptyState } from "./StudioPrimitives.jsx";

export default function ToolsMcpSubTab({
  mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm,
  mcpTransport, setMcpTransport, saveMcp, toggleMcpEnabled, deleteMcp, bulkDeleteMcps, isBusy,
}) {
  const [poolMap, setPoolMap] = useState({});
  const [resetting, setResetting] = useState("");
  const mountedRef = useRef(true);
  const poolAbortRef = useRef(null);

  const refreshPool = useCallback(async () => {
    if (poolAbortRef.current) {
      try { poolAbortRef.current.abort(); } catch {}
    }
    const ctrl = new AbortController();
    poolAbortRef.current = ctrl;
    try {
      const r = await fetch("/api/mcps/pool", {
        headers: getAuthHeaders(),
        signal: ctrl.signal,
      });
      if (!r.ok) return;
      const d = await r.json();
      if (!mountedRef.current || poolAbortRef.current !== ctrl) return;
      if (d?.ok && Array.isArray(d.pool)) {
        const next = {};
        for (const item of d.pool) {
          if (item?.name) next[String(item.name).toLowerCase()] = item;
        }
        setPoolMap(next);
      }
    } catch (e) {
      if (e?.name === "AbortError") return;
    } finally {
      if (poolAbortRef.current === ctrl) poolAbortRef.current = null;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (poolAbortRef.current) {
        try { poolAbortRef.current.abort(); } catch {}
        poolAbortRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    refreshPool();
  }, [refreshPool, mcps.length]);

  const resetPoolItem = async (name) => {
    setResetting(name);
    try {
      const r = await fetch("/api/mcps/pool/reset", {
        method: "POST",
        headers: { "Content-Type": "application/json", ...getAuthHeaders() },
        body: JSON.stringify({ name }),
      });
      if (r.ok && mountedRef.current) {
        await refreshPool();
      }
    } catch {
      // ağ hatası sessizce yakalanır, durum temizlenir
    } finally {
      if (mountedRef.current) setResetting("");
    }
  };
  return (
    <div className="space-y-4">
      <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden">
        <div className="min-h-[52px] px-4 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
              <Server className="w-4 h-4 text-[var(--accent-text)]" />
            </span>
            <span className="text-xs font-semibold text-[var(--text-primary)]">
              Yeni MCP Sunucusu Bağla
            </span>
          </div>
          <div className="flex items-center gap-2">
            <SegmentedControl
              value={mcpTransport}
              onChange={(v) => {
                setMcpTransport(v);
                if (v === "http") setMcpForm({ ...mcpForm, command: "", args: "" });
                else setMcpForm({ ...mcpForm, url: "", command: mcpForm.command || "npx" });
              }}
              options={[
                { value: "stdio", label: "stdio (Komut)" },
                { value: "http", label: "HTTP (URL)" },
              ]}
            />
            <Button
              size="xs"
              variant="primary"
              disabled={isBusy("saveMcp")}
              onClick={saveMcp}
              className="!h-8 !rounded-xl"
            >
              <Plus className="w-3.5 h-3.5" />
              Ekle
            </Button>
          </div>
        </div>

        <div className="p-4 grid grid-cols-1 sm:grid-cols-12 gap-3">
          <div className="sm:col-span-3 space-y-1.5">
            <span className="text-[10.5px] font-medium text-[var(--text-muted)]">Sunucu Adı</span>
            <input
              value={mcpForm.name}
              onChange={(e) => setMcpForm({ ...mcpForm, name: e.target.value })}
              placeholder="ör. github"
              className="w-full ui-input !h-9 !rounded-xl text-xs"
            />
          </div>
          {mcpTransport === "stdio" ? (
            <>
              <div className="sm:col-span-3 space-y-1.5">
                <span className="text-[10.5px] font-medium text-[var(--text-muted)]">Komut</span>
                <input
                  value={mcpForm.command}
                  onChange={(e) => setMcpForm({ ...mcpForm, command: e.target.value })}
                  placeholder="npx / uvx / node"
                  className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
                />
              </div>
              <div className="sm:col-span-6 space-y-1.5">
                <span className="text-[10.5px] font-medium text-[var(--text-muted)]">Argümanlar</span>
                <input
                  value={mcpForm.args}
                  onChange={(e) => setMcpForm({ ...mcpForm, args: e.target.value })}
                  placeholder="-y @modelcontextprotocol/server-github"
                  className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
                />
              </div>
            </>
          ) : (
            <div className="sm:col-span-9 space-y-1.5">
              <span className="text-[10.5px] font-medium text-[var(--text-muted)]">Uç Nokta URL</span>
              <input
                value={mcpForm.url}
                onChange={(e) => setMcpForm({ ...mcpForm, url: e.target.value })}
                placeholder="Sunucu MCP JSON-RPC adresi"
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
              />
            </div>
          )}
        </div>
      </div>

      <BulkBar
        count={selectedMcps.length}
        total={mcps.length}
        busy={isBusy("bulkMcp")}
        onSelectAll={() => setSelectedMcps(mcps.map((m) => m.name))}
        onClear={() => setSelectedMcps([])}
        onDelete={bulkDeleteMcps}
      />

      {mcps.length === 0 ? (
        <EmptyState
          icon={Server}
          title="Kayıtlı harici araç sunucusu yok"
          desc="Yukarıdan bilgisayarındaki bir komutu veya internet adresini ekleyerek dış araç bağlayabilirsin."
        />
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {mcps.map((m) => {
            const checked = selectedMcps.includes(m.name);
            const isHttp = Boolean(m.url);
            const warmInfo = poolMap[String(m.name || "").toLowerCase()] || null;
            const cmdText =
              m.url ||
              `${m.command || ""} ${Array.isArray(m.args) ? m.args.join(" ") : m.args || ""}`.trim();
            return (
              <div
                key={m.name}
                className="group p-4 rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)] transition space-y-3"
              >
                <div className="flex items-start justify-between gap-2.5">
                  <div className="flex items-center gap-2.5 min-w-0">
                    <div
                      className={`shrink-0 transition-opacity ${
                        checked || selectedMcps.length > 0
                          ? "opacity-100"
                          : "opacity-0 group-hover:opacity-100 focus-within:opacity-100"
                      }`}
                    >
                      <Checkbox
                        checked={checked}
                        onChange={(val) =>
                          setSelectedMcps((prev) =>
                            val ? [...prev, m.name] : prev.filter((x) => x !== m.name)
                          )
                        }
                      />
                    </div>
                    <div className="w-8 h-8 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                      {isHttp ? (
                        <Globe className="w-4 h-4 text-[var(--info-text)]" />
                      ) : (
                        <Terminal className="w-4 h-4 text-[var(--accent-text)]" />
                      )}
                    </div>
                    <div className="min-w-0">
                      <div className="text-xs font-semibold text-[var(--text-primary)] truncate">
                        {m.name}
                      </div>
                      <div className="flex flex-wrap items-center gap-1 mt-1">
                        <Badge tone={isHttp ? "info" : "neutral"}>
                          {isHttp ? "HTTP" : "stdio"}
                        </Badge>
                        {m.source && (
                          <Badge tone="neutral">
                            {m.source === "registry_db" ? "DB" : "JSON"}
                          </Badge>
                        )}
                        {!isHttp && m.enabled !== false && m.enable !== false && (
                          <Badge tone={warmInfo ? (warmInfo.busy ? "warn" : "accent") : "neutral"} className="tabular">
                            {warmInfo ? (warmInfo.busy ? "Çalışıyor…" : `Sıcak (${warmInfo.call_count || 0})`) : "Soğuk"}
                          </Badge>
                        )}
                        {m.permission_mode && (
                          <Badge tone={m.permission_mode === "always_allow" ? "warn" : "neutral"}>
                            {m.permission_mode === "always_ask"
                              ? "Her Zaman Sor"
                              : m.permission_mode === "always_allow"
                                ? "Her Zaman İzin"
                                : "Değişiklikte Sor"}
                          </Badge>
                        )}
                        {(m.enabled === false || m.enable === false) && (
                          <Badge tone="warn">Pasif</Badge>
                        )}
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    {typeof toggleMcpEnabled === "function" && (
                      <Button
                        size="xs"
                        variant={m.enabled !== false && m.enable !== false ? "secondary" : "ghost"}
                        title={m.enabled !== false && m.enable !== false ? "MCP sunucusunu pasifleştir" : "MCP sunucusunu etkinleştir"}
                        disabled={isBusy(`toggleMcp:${m.name}`)}
                        onClick={() => toggleMcpEnabled(m)}
                        className="!h-8 !w-8 !p-0 !rounded-xl"
                      >
                        <Power className={`w-3.5 h-3.5 ${m.enabled !== false && m.enable !== false ? "text-[var(--success-text)]" : "text-[var(--text-muted)]"}`} />
                      </Button>
                    )}
                    {warmInfo && (
                      <Button
                        size="xs"
                        variant="ghost"
                        title="Sıcak MCP bağlantısını sıfırla"
                        disabled={resetting === m.name}
                        onClick={() => resetPoolItem(m.name)}
                        className="!h-8 !w-8 !p-0 !rounded-xl"
                      >
                        <RotateCw className={`w-3.5 h-3.5 ${resetting === m.name ? "animate-spin" : ""}`} />
                      </Button>
                    )}
                    <Button
                      size="xs"
                      variant="danger"
                      onClick={() => deleteMcp(m.name)}
                      className="!h-8 !w-8 !p-0 !rounded-xl"
                      title="MCP sunucusunu sil"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </Button>
                  </div>
                </div>
                <div className="px-3 py-2 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-secondary)] truncate">
                  {cmdText || "(komut belirtilmedi)"}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
