import React, { useCallback, useEffect, useRef, useState } from "react";
import { ListTree, Plug, Plus, RotateCw, Trash2 } from "lucide-react";
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import { PillGroup, ToggleSwitch } from "../common/SettingControls.jsx";
import { BulkBar, Checkbox, EmptyState, Field, IconButton, PageActions, Row, Section, Tag } from "../common/StudioPrimitives.jsx";

const isOn = (m) => m.enabled !== false && m.enable !== false;
const commandOf = (m) => m.url || `${m.command || ""} ${Array.isArray(m.args) ? m.args.join(" ") : m.args || ""}`.trim();
const WAYS = [{ value: "command", label: "Komut" }, { value: "url", label: "İnternet adresi" }, { value: "paste", label: "Hazır ayarı yapıştır" }];

function AddServer({ first, form, setForm, saveMcp, isBusy, toast, onAdded, onClose }) {
  const [way, setWay] = useState(first);
  const [raw, setRaw] = useState("");
  const [importing, setImporting] = useState(false);
  const pick = (next) => {
    setWay(next);
    if (next === "url") setForm({ ...form, command: "", args: "" });
    else setForm({ ...form, url: "", command: form.command || "npx" });
  };
  const set = (key) => (e) => setForm({ ...form, [key]: e.target.value });
  const importConfig = async () => {
    setImporting(true);
    try {
      const r = await api("/api/mcp/import", { method: "POST", body: JSON.stringify({ config: raw }) });
      if (!r.ok) return toast?.(r.error || "Ayar okunamadı.", "err");
      toast?.(`${(r.imported || []).length} MCP sunucusu eklendi.`);
      onAdded();
      onClose();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setImporting(false);
    }
  };
  const ready = form.name.trim() && (way === "url" ? form.url.trim() : form.command.trim());
  return (
    <Section data-setting="mcp-import" title="Yeni sunucu">
      <div className="flex flex-col gap-4 items-start">
        <PillGroup label="Nasıl eklenecek" value={way} onChange={pick} options={WAYS} />
        {way === "paste" ? (
          <Field label="Ayar metni" hint="Claude Desktop ya da Cursor ayarındaki JSON'u veya sunucunun komutunu olduğu gibi yapıştır." className="w-full">
            <textarea autoFocus className="ui-input font-mono min-h-[140px] resize-y" value={raw} onChange={(e) => setRaw(e.target.value)} placeholder={'{ "mcpServers": { "github": { "command": "npx", "args": ["-y", "…"] } } }'} spellCheck={false} />
          </Field>
        ) : (
          <div className="st-form w-full">
            <Field label="Ad" className={way === "url" ? "" : "is-full"}><input className="ui-input" value={form.name} onChange={set("name")} placeholder="github" /></Field>
            {way === "url" ? (
              <Field label="Adres"><input className="ui-input" value={form.url} onChange={set("url")} placeholder="https://…/mcp" /></Field>
            ) : (
              <>
                <Field label="Komut"><input className="ui-input" value={form.command} onChange={set("command")} placeholder="npx, uvx ya da node" /></Field>
                <Field label="Komuttan sonra yazılacaklar"><input className="ui-input" value={form.args} onChange={set("args")} placeholder="-y @modelcontextprotocol/server-github" /></Field>
              </>
            )}
          </div>
        )}
        <div className="st-acts self-end">
          <Button size="md" variant="ghost" onClick={onClose}>Kapat</Button>
          {way === "paste" ? (
            <Button size="md" variant="primary" disabled={importing || !raw.trim()} onClick={importConfig}>{importing ? "Ekleniyor…" : "Ekle"}</Button>
          ) : (
            <Button size="md" variant="primary" disabled={isBusy("saveMcp") || !ready} onClick={saveMcp}>{isBusy("saveMcp") ? "Ekleniyor…" : "Ekle"}</Button>
          )}
        </div>
      </div>
    </Section>
  );
}

export default function McpPage({ place, mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm, saveMcp, toggleMcpEnabled, deleteMcp, bulkDeleteMcps, isBusy, toast, onReload }) {
  const [adding, setAdding] = useState(place.item === "mcp-import" ? "paste" : "");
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
  const [indexing, setIndexing] = useState(false);
  /** Açık sunuculara bağlanıp araçlarını `find_tool` dizinine yazar. */
  const indexTools = useCallback(async (name = "") => {
    setIndexing(true);
    try {
      const { results = [] } = await api("/api/mcps/index", { method: "POST", timeoutMs: 120000, body: JSON.stringify(name ? { name } : {}) });
      const bad = results.filter((r) => !r.ok);
      if (bad.length) toast?.(bad.map((r) => `${r.name}: ${r.error}`).join("\n"), "err");
      else if (results.length) toast?.(`${results.reduce((n, r) => n + r.count, 0)} araç bulundu, asistan artık arayıp kullanabilir.`);
      if (mountedRef.current) await Promise.all([onReload(), refreshPool()]);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      if (mountedRef.current) setIndexing(false);
    }
  }, [toast, onReload, refreshPool]);
  // Yeni eklenen ya da açılan sunucunun araçları kendiliğinden keşfedilir.
  const fresh = mcps.find((m) => isOn(m) && m.tool_count === 0)?.name || "";
  const tried = useRef(new Set());
  useEffect(() => {
    if (!fresh || indexing || tried.current.has(fresh)) return;
    tried.current.add(fresh);
    indexTools(fresh);
  }, [fresh, indexing, indexTools]);
  const count = selectedMcps.length;
  return (
    <>
      <PageActions>
        {mcps.some(isOn) && <Button size="md" variant="ghost" disabled={indexing} onClick={() => indexTools()}><ListTree className="w-4 h-4" /> {indexing ? "İndeksleniyor…" : "Araçları indeksle"}</Button>}
        {!adding && <Button size="md" variant="primary" onClick={() => setAdding("command")}><Plus className="w-4 h-4" /> Sunucu ekle</Button>}
      </PageActions>
      {adding && <AddServer first={adding} form={mcpForm} setForm={setMcpForm} saveMcp={saveMcp} isBusy={isBusy} toast={toast} onAdded={onReload} onClose={() => setAdding("")} />}
      <BulkBar count={count} total={mcps.length} busy={isBusy("bulkMcp")} onSelectAll={() => setSelectedMcps(mcps.map((m) => m.name))} onClear={() => setSelectedMcps([])} onDelete={bulkDeleteMcps} />
      {!mcps.length && !adding && <EmptyState icon={Plug} title="Henüz MCP sunucusu yok" desc="GitHub, takvim ya da veritabanı gibi hizmetleri asistana araç olarak bağlar." />}
      <div className="st-list">
        {mcps.map((m) => {
          const on = isOn(m);
          const warm = poolMap[String(m.name || "").toLowerCase()];
          const state = on && warm && (warm.busy ? ["warn", "Çalışıyor"] : ["on", `Bağlı, ${warm.call_count || 0} çağrı`]);
          return (
            <Row
              key={m.name}
              lead={<Checkbox checked={selectedMcps.includes(m.name)} label={`${m.name}: seç`} onChange={(v) => setSelectedMcps((prev) => (v ? [...prev, m.name] : prev.filter((x) => x !== m.name)))} />}
              title={<>{m.name}{m.tool_count > 0 && <span className="ml-2 text-[12.5px] font-normal text-[var(--text-muted)] tabular-nums">{m.tool_count} araç</span>}</>}
              meta={<span className="font-mono break-all">{commandOf(m) || "Komut yazılmamış"}</span>}
              right={
                <>
                  {state && <Tag tone={state[0]}>{state[1]}</Tag>}
                  {warm && <IconButton icon={RotateCw} busy={resetting === m.name} disabled={resetting === m.name} label="Bağlantıyı yeniden kur" onClick={() => resetPoolItem(m.name)} />}
                  <ToggleSwitch label={`${m.name}: açık`} labelOn="" checked={on} disabled={isBusy(`toggleMcp:${m.name}`)} onChange={() => toggleMcpEnabled(m)} />
                  <IconButton danger icon={Trash2} label="Sunucuyu sil" onClick={() => deleteMcp(m.name)} />
                </>
              }
            />
          );
        })}
      </div>
    </>
  );
}
