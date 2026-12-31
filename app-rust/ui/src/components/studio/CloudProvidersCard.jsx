import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useCallback, useEffect, useState } from "react";
import { Cloud, Play, Plus, Trash2, Zap } from "lucide-react";
import { api } from "../../api.js";
import { Badge, Button } from "../ui.jsx";

function isSafeHttpUrl(raw) {
  try {
    const u = new URL(String(raw || "").trim());
    return u.protocol === "http:" || u.protocol === "https:";
  } catch {
    return false;
  }
}

export default function CloudProvidersCard({ onActivated, toast }) {
  const [providers, setProviders] = useState([]);
  const [activeId, setActiveId] = useState("local");
  const [edits, setEdits] = useState({});
  const [busyMap, setBusyMap] = useState({});
  const setBusyKey = (k, val) => setBusyMap((prev) => ({ ...prev, [k]: val }));
  const [testResult, setTestResult] = useState({});
  const [customOpen, setCustomOpen] = useState(false);
  const [customForm, setCustomForm] = useState({
    id: "",
    name: "",
    base_url: "",
    model: "",
    api_key: "",
  });

  const loadProviders = useCallback(async () => {
    try {
      const d = await api("/api/cloud/providers");
      if (d?.ok && Array.isArray(d.providers)) {
        setProviders(d.providers);
        setActiveId(d.active_id || "local");
      }
    } catch {}
  }, []);

  useEffect(() => {
    loadProviders();
  }, [loadProviders]);

  const getField = (p, key, fallback = "") =>
    edits[p.id]?.[key] !== undefined ? edits[p.id][key] : fallback;

  const setField = (id, key, val) => {
    setEdits((prev) => ({ ...prev, [id]: { ...prev[id], [key]: val } }));
  };

  const saveProvider = async (p) => {
    const key = `save:${p.id}`;
    if (busyMap[key]) return;
    const baseUrl = getField(p, "base_url", p.base_url || "");
    if (baseUrl && !isSafeHttpUrl(baseUrl)) {
      toast?.("Geçerli bir http/https bağlantı adresi girin", "err");
      return;
    }
    setBusyKey(key, true);
    try {
      const body = {
        id: p.id,
        provider: p.provider,
        name: p.name,
        model: getField(p, "model", p.model || ""),
        account_id: getField(p, "account_id", ""),
        api_key: getField(p, "api_key", ""),
        enabled: true,
      };
      if (p.provider !== "cloudflare" || edits[p.id]?.base_url !== undefined) {
        body.base_url = baseUrl;
      }
      const d = await api("/api/cloud/providers", {
        method: "POST",
        body: JSON.stringify(body),
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setActiveId(d.active_id || "local");
        setEdits((prev) => ({ ...prev, [p.id]: {} }));
        toast?.(`${p.name} kaydedildi`, "ok");
      } else {
        toast?.(d?.error || "Kaydedilemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Kaydetme sırasında bağlantı hatası", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const testProvider = async (p) => {
    const key = `test:${p.id}`;
    if (busyMap[key]) return;
    setBusyKey(key, true);
    try {
      const d = await api("/api/cloud/providers/test", {
        method: "POST",
        body: JSON.stringify({ id: p.id }),
      });
      setTestResult((prev) => ({ ...prev, [p.id]: d }));
      if (d?.ok) toast?.(`${p.name}: OK (${d.latency_ms} ms)`, "ok");
      else toast?.(d?.error || "Bağlantı testi başarısız", "err");
    } catch (e) {
      toast?.(e?.message || "Bağlantı testi sırasında hata oluştu", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const activateProvider = async (id) => {
    const key = `act:${id}`;
    if (busyMap[key]) return;
    setBusyKey(key, true);
    try {
      const d = await api("/api/cloud/providers/activate", {
        method: "POST",
        body: JSON.stringify({ id }),
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setActiveId(d.active_id || "local");
        onActivated?.();
        toast?.(
          id === "local" ? "Yerel Qwen4 / Strata modeline dönüldü" : `${id} bulut modeli aktifleştirildi`,
          "ok"
        );
      } else {
        toast?.(d?.error || "Aktifleştirilemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Aktifleştirme sırasında hata oluştu", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const deleteProvider = async (id) => {
    const key = `del:${id}`;
    if (busyMap[key]) return;
    const ok = await confirmAction({
      title: "Sağlayıcıyı Sil",
      description: `"${id}" bulut sağlayıcısı yapılandırmadan kaldırılacak.`,
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    setBusyKey(key, true);
    try {
      const d = await api(`/api/cloud/providers/${encodeURIComponent(id)}`, {
        method: "DELETE",
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setActiveId(d.active_id || "local");
        onActivated?.();
        toast?.(`${id} temizlendi / silindi`, "ok");
      } else {
        toast?.(d?.error || "Silinemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Silme sırasında bağlantı hatası", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const addCustom = async () => {
    const id = customForm.id.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "");
    if (!id || !customForm.base_url.trim()) {
      toast?.("Sağlayıcı kısa adı ve bağlantı adresi gerekli", "err");
      return;
    }
    if (!isSafeHttpUrl(customForm.base_url.trim())) {
      toast?.("Geçerli bir http/https bağlantı adresi girin", "err");
      return;
    }
    if (busyMap.custom) return;
    setBusyKey("custom", true);
    try {
      const d = await api("/api/cloud/providers", {
        method: "POST",
        body: JSON.stringify({
          id,
          provider: "custom",
          name: customForm.name.trim() || id,
          base_url: customForm.base_url.trim(),
          model: customForm.model.trim() || "gpt-4o-mini",
          api_key: customForm.api_key.trim(),
          enabled: true,
        }),
      });
      if (d?.ok) {
        setProviders(d.providers || []);
        setCustomForm({ id: "", name: "", base_url: "", model: "", api_key: "" });
        setCustomOpen(false);
        toast?.("Özel bulut sağlayıcısı eklendi", "ok");
      } else {
        toast?.(d?.error || "Özel sağlayıcı eklenemedi", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Özel sağlayıcı eklenirken bağlantı hatası", "err");
    } finally {
      setBusyKey("custom", false);
    }
  };

  return (
    <div className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] overflow-hidden shrink-0">
      <div className="min-h-[52px] px-4 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2.5 min-w-0">
          <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
            <Cloud className="w-4 h-4 text-[var(--accent-text)]" />
          </span>
          <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
            Bulut Model Sağlayıcıları (Gemini · OpenAI · Anthropic · Cloudflare)
          </span>
          <Badge tone={activeId !== "local" ? "accent" : "neutral"} className="shrink-0">
            {activeId !== "local" ? `Aktif: ${activeId}` : "Yerel Model Aktif"}
          </Badge>
        </div>
        <div className="flex items-center gap-2 shrink-0">
          {activeId !== "local" && (
            <Button
              size="xs"
              variant="secondary"
              disabled={Boolean(busyMap["act:local"])}
              onClick={() => activateProvider("local")}
              className="!h-8 !rounded-xl"
            >
              Yerel Modele Dön
            </Button>
          )}
          <Button
            size="xs"
            variant="secondary"
            onClick={() => setCustomOpen((v) => !v)}
            className="!h-8 !rounded-xl"
          >
            <Plus className="w-3.5 h-3.5" />
            Özel API
          </Button>
        </div>
      </div>

      {customOpen && (
        <div className="p-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/60 grid grid-cols-1 @md:grid-cols-12 gap-2.5 items-center">
          <input
            value={customForm.id}
            onChange={(e) => setCustomForm({ ...customForm, id: e.target.value })}
            placeholder="ID (ör. openrouter)"
            className="@md:col-span-2 ui-input !h-9 !rounded-xl text-xs font-mono"
          />
          <input
            value={customForm.base_url}
            onChange={(e) => setCustomForm({ ...customForm, base_url: e.target.value })}
            placeholder="https://openrouter.ai/api/v1"
            className="@md:col-span-4 ui-input !h-9 !rounded-xl text-xs font-mono"
          />
          <input
            value={customForm.model}
            onChange={(e) => setCustomForm({ ...customForm, model: e.target.value })}
            placeholder="Model adı"
            className="@md:col-span-3 ui-input !h-9 !rounded-xl text-xs font-mono"
          />
          <div className="@md:col-span-3 flex items-center gap-2">
            <input
              type="password"
              value={customForm.api_key}
              onChange={(e) => setCustomForm({ ...customForm, api_key: e.target.value })}
              placeholder="API Key"
              className="ui-input !h-9 !rounded-xl text-xs font-mono flex-1 min-w-0"
            />
            <Button
              size="xs"
              variant="primary"
              disabled={Boolean(busyMap.custom)}
              onClick={addCustom}
              className="!h-9 !rounded-xl shrink-0"
            >
              Ekle
            </Button>
          </div>
        </div>
      )}

      <div className="p-4 grid grid-cols-1 @xl:grid-cols-2 gap-4">
        {providers.map((p) => {
          const isAct = activeId === p.id;
          const tr = testResult[p.id];
          return (
            <div
              key={p.id}
              className={`min-w-0 p-4 rounded-2xl border transition space-y-3 ${
                isAct
                  ? "border-[var(--accent-border)] bg-[var(--accent-soft)]/25"
                  : "border-[var(--border)] bg-[var(--bg-canvas)]/55"
              }`}
            >
              <div className="flex flex-wrap items-center justify-between gap-2 min-w-0">
                <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                  <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                    {p.name}
                  </span>
                  {p.has_key && <Badge tone="info">{p.api_key_masked || "Anahtarlı"}</Badge>}
                  {p.env_detected && <Badge tone="neutral">ENV</Badge>}
                  {isAct && <Badge tone="accent">Aktif</Badge>}
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <Button
                    size="xs"
                    variant="ghost"
                    disabled={Boolean(busyMap[`test:${p.id}`]) || !p.has_key}
                    onClick={() => testProvider(p)}
                    title="Canlı bağlantı testi"
                    className="!h-8 !rounded-xl"
                  >
                    <Zap className="w-3.5 h-3.5" />
                    Test
                  </Button>
                  <Button
                    size="xs"
                    variant={isAct ? "secondary" : "primary"}
                    disabled={Boolean(busyMap[`act:${p.id}`]) || !p.has_key || isAct}
                    onClick={() => activateProvider(p.id)}
                    className="!h-8 !rounded-xl"
                  >
                    <Play className="w-3 h-3 fill-current" />
                    {isAct ? "Kullanımda" : "Kullan"}
                  </Button>
                  {(p.has_key || !["gemini", "openai", "anthropic", "cloudflare"].includes(p.id)) && (
                    <Button
                      size="xs"
                      variant="danger"
                      disabled={Boolean(busyMap[`del:${p.id}`])}
                      onClick={() => deleteProvider(p.id)}
                      title="Anahtarı temizle / sil"
                      className="!h-8 !w-8 !p-0 !rounded-xl"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </Button>
                  )}
                </div>
              </div>

              <div className="space-y-2.5 min-w-0">
                <input
                  value={getField(p, "model", p.model || "")}
                  onChange={(e) => setField(p.id, "model", e.target.value)}
                  placeholder="Model adı"
                  className="w-full min-w-0 ui-input !h-9 !rounded-xl text-xs font-mono"
                />
                <div className="flex items-center gap-2 min-w-0">
                  <input
                    type="password"
                    value={getField(p, "api_key", "")}
                    onChange={(e) => setField(p.id, "api_key", e.target.value)}
                    placeholder={p.has_key ? "Yeni anahtar (değiştirmek için)" : "API Anahtarı girin"}
                    className="min-w-0 flex-1 ui-input !h-9 !rounded-xl text-xs font-mono"
                  />
                  <Button
                    size="xs"
                    variant="secondary"
                    className="!h-9 !rounded-xl shrink-0"
                    disabled={Boolean(busyMap[`save:${p.id}`])}
                    onClick={() => saveProvider(p)}
                  >
                    Kaydet
                  </Button>
                </div>
              </div>

              {p.provider === "cloudflare" && (
                <input
                  value={getField(p, "account_id", "")}
                  onChange={(e) => setField(p.id, "account_id", e.target.value)}
                  placeholder={p.has_account_id ? `Account ID (${p.account_id_masked})` : "Cloudflare Account ID"}
                  className="w-full min-w-0 ui-input !h-9 !rounded-xl text-xs font-mono"
                />
              )}

              {tr && (
                <div
                  className={`text-[11px] font-mono tabular truncate ${
                    tr.ok ? "text-[var(--success-text)]" : "text-[var(--danger-text)]"
                  }`}
                >
                  {tr.ok ? `✓ ${tr.model} (${tr.latency_ms} ms): ${tr.reply}` : `✕ ${tr.error}`}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
