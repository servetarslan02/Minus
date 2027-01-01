import React, { useCallback, useEffect, useRef, useState } from "react";
import { RotateCw, Trash2 } from "lucide-react";
import { api } from "../../api.js";
import { Button, Mark } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { Choices, Empty, Field, Many, Module, Switch } from "../settings/kit.jsx";
import { BulkBar, Checkbox } from "./StudioPrimitives.jsx";

export default function ToolsMcpSubTab({
  mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm,
  mcpTransport, setMcpTransport, saveMcp, toggleMcpEnabled, deleteMcp, bulkDeleteMcps, isBusy, toast,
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
      const d = await api("/api/mcps/pool", { signal: ctrl.signal });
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
      const r = await api("/api/mcps/pool/reset", {
        method: "POST",
        body: JSON.stringify({ name }),
      });
      if (r?.ok === false) {
        if (mountedRef.current) toast?.(r.error || `MCP havuzu sıfırlanamadı (${name}).`, "err");
        return;
      }
      if (mountedRef.current) {
        toast?.(`MCP bağlantısı sıfırlandı: ${name}`);
        await refreshPool();
      }
    } catch (e) {
      if (mountedRef.current) {
        toast?.(`MCP havuzu sıfırlanamadı: ${e?.message || "Ağ hatası"}`, "err");
      }
    } finally {
      if (mountedRef.current) setResetting("");
    }
  };
  const isOn = (m) => m.enabled !== false && m.enable !== false;
  return (
    <>
      <Module id="mcp" sub={mcps.length ? `${mcps.length} sunucunun ${mcps.filter(isOn).length} tanesi açık` : "Asistana dışarıdan araç ekler"}>
        <div data-setting="mcp-list">
          <BulkBar count={selectedMcps.length} total={mcps.length} busy={isBusy("bulkMcp")} onSelectAll={() => setSelectedMcps(mcps.map((m) => m.name))} onClear={() => setSelectedMcps([])} onDelete={bulkDeleteMcps} />
          {mcps.length === 0 && <Empty title="Henüz sunucu yok" desc="Sunucu ekle kartından bir komut ya da internet adresi ekleyebilirsin." />}
          <Many items={mcps} noun="sunucu" text={(m) => `${m.name} ${m.command || ""} ${m.url || ""}`} render={(m) => {
              const on = isOn(m);
              const warm = poolMap[String(m.name || "").toLowerCase()] || null;
              const command = m.url || `${m.command || ""} ${Array.isArray(m.args) ? m.args.join(" ") : m.args || ""}`.trim();
              const state = !on ? "Kapalı" : m.url ? "Açık" : warm ? (warm.busy ? "Çalışıyor" : `Bağlı, ${warm.call_count || 0} çağrı`) : "Gerektiğinde açılır";
              return (
                <div key={m.name} className="set-item cv-row py-2.5">
                  <Checkbox checked={selectedMcps.includes(m.name)} label={`${m.name} seç`} onChange={(val) => setSelectedMcps((prev) => (val ? [...prev, m.name] : prev.filter((x) => x !== m.name)))} />
                  <Mark state={warm && on ? "on" : "off"} />
                  <div className="min-w-0 flex-1">
                    <div className="set-item-line"><span className="truncate font-medium">{m.name}</span><span className="set-item-meta">{state}</span></div>
                    <div className="truncate font-mono text-[12px] text-[var(--text-muted)]" title={command}>{command || "Komut yazılmamış"}</div>
                  </div>
                  <span className="set-item-tail">
                    {warm && <PanelButton icon={RotateCw} label="Bağlantıyı sıfırla" disabled={resetting === m.name} iconClassName={resetting === m.name ? "animate-spin" : ""} onClick={() => resetPoolItem(m.name)} />}
                    <PanelButton icon={Trash2} label={`${m.name} sunucusunu sil`} danger onClick={() => deleteMcp(m.name)} />
                    <Switch label={`${m.name} açık`} checked={on} disabled={isBusy(`toggleMcp:${m.name}`)} onChange={() => toggleMcpEnabled(m)} />
                  </span>
                </div>
              );
            }} />
        </div>
      </Module>
      <Module
        id="mcp-new"
        sub="Komutla çalışan ya da internet adresi olan"
        actions={
          <Choices
            label="Bağlantı türü"
            value={mcpTransport}
            onChange={(v) => {
              setMcpTransport(v);
              if (v === "http") setMcpForm({ ...mcpForm, command: "", args: "" });
              else setMcpForm({ ...mcpForm, url: "", command: mcpForm.command || "npx" });
            }}
            options={[{ value: "stdio", label: "Komutla çalışan" }, { value: "http", label: "İnternet adresi" }]}
          />
        }
      >
        <form className="set-form" data-setting="mcp-add" onSubmit={(e) => { e.preventDefault(); saveMcp(); }}>
          <Field label="Adı" span={3}>
            <input value={mcpForm.name} onChange={(e) => setMcpForm({ ...mcpForm, name: e.target.value })} placeholder="github" className="ui-input" />
          </Field>
          {mcpTransport === "stdio" ? (
            <>
              <Field label="Komut" span={2}>
                <input value={mcpForm.command} onChange={(e) => setMcpForm({ ...mcpForm, command: e.target.value })} placeholder="npx" className="ui-input font-mono" />
              </Field>
              <Field label="Parametreler" span={5}>
                <input value={mcpForm.args} onChange={(e) => setMcpForm({ ...mcpForm, args: e.target.value })} placeholder="-y @modelcontextprotocol/server-github" className="ui-input font-mono" />
              </Field>
            </>
          ) : (
            <Field label="Adres" span={6}>
              <input value={mcpForm.url} onChange={(e) => setMcpForm({ ...mcpForm, url: e.target.value })} placeholder="https://sunucu/mcp" className="ui-input font-mono" />
            </Field>
          )}
          <div data-span={2} className="flex justify-end">
            <Button type="submit" variant="primary" className="!h-[34px]" disabled={isBusy("saveMcp") || !mcpForm.name.trim()}>Ekle</Button>
          </div>
        </form>
      </Module>
    </>
  );
}
