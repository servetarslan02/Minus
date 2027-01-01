import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useCallback, useEffect, useState } from "react";
import { api } from "../../api.js";
import { Button, Mark } from "../ui.jsx";
import ModelBrandIcon from "../ModelBrandIcon.jsx";
import { Many, Field, Module, Notice, Page } from "../settings/kit.jsx";

function isSafeHttpUrl(raw) {
  try {
    const u = new URL(String(raw || "").trim());
    return u.protocol === "http:" || u.protocol === "https:";
  } catch {
    return false;
  }
}

/** Bulut sağlayıcılarının listesi ve işlemleri; Modeller sayfası ile bulut penceresi aynı hâli paylaşır. */
export function useCloudProviders({ open, onActivated, toast }) {
  const [providers, setProviders] = useState([]);
  const [activeId, setActiveId] = useState("local");
  const [edits, setEdits] = useState({});
  const [busyMap, setBusyMap] = useState({});
  const setBusyKey = (k, val) => setBusyMap((prev) => ({ ...prev, [k]: val }));
  const [testResult, setTestResult] = useState({});
  const [customForm, setCustomForm] = useState({
    id: "",
    name: "",
    base_url: "",
    model: "",
    api_key: "",
  });

  const [loadError, setLoadError] = useState("");
  const loadProviders = useCallback(async () => {
    try {
      const d = await api("/api/cloud/providers");
      if (d?.ok && Array.isArray(d.providers)) {
        setProviders(d.providers);
        setActiveId(d.active_id || "local");
        setLoadError("");
      } else setLoadError(d?.error || "Sunucu yanıt vermedi.");
    } catch (e) {
      setLoadError(e.message);
    }
  }, []);

  useEffect(() => {
    if (open) loadProviders();
  }, [open, loadProviders]);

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
      toast?.("Adres http:// ya da https:// ile başlamalı.", "err");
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
      // Boş bırakılan sınır 0 olarak gider: o zaman sağlayıcı belirler.
      if (edits[p.id]?.max_tokens !== undefined) body.max_tokens = Math.max(0, Math.round(Number(edits[p.id].max_tokens) || 0));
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
        toast?.(`${p.name} kaydedildi.`, "ok");
      } else {
        toast?.(d?.error || "Kaydedilemedi.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Kaydedilemedi, Minus'a ulaşılamadı.", "err");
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
      if (d?.ok) toast?.(`${p.name} ${d.latency_ms} ms içinde yanıt verdi.`, "ok");
      else toast?.(d?.error || "Bağlantı kurulamadı.", "err");
    } catch (e) {
      toast?.(e?.message || "Bağlantı denenemedi.", "err");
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
          id === "local" ? "Yerel modele dönüldü." : `${d.providers?.find((x) => x.id === id)?.name || id} kullanılıyor.`,
          "ok"
        );
      } else {
        toast?.(d?.error || "Bu modele geçilemedi.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Bu modele geçilemedi.", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const deleteProvider = async (id) => {
    const key = `del:${id}`;
    if (busyMap[key]) return;
    const ok = await confirmAction({
      title: "Sağlayıcıyı sil",
      description: `"${id}" ve kayıtlı anahtarı silinecek.`,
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
        toast?.(`${id} silindi.`, "ok");
      } else {
        toast?.(d?.error || "Silinemedi.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Silinemedi.", "err");
    } finally {
      setBusyKey(key, false);
    }
  };

  const addCustom = async () => {
    const id = customForm.id.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "");
    if (!id || !customForm.base_url.trim()) {
      toast?.("Kısa ad ve adres gerekli.", "err");
      return;
    }
    if (!isSafeHttpUrl(customForm.base_url.trim())) {
      toast?.("Adres http:// ya da https:// ile başlamalı.", "err");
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
        toast?.("Sağlayıcı eklendi.", "ok");
      } else {
        toast?.(d?.error || "Sağlayıcı eklenemedi.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Sağlayıcı eklenemedi.", "err");
    } finally {
      setBusyKey("custom", false);
    }
  };

  return { providers, loadError, loadProviders, activeId, edits, getField, setField, saveProvider, testProvider, activateProvider, deleteProvider, addCustom, customForm, setCustomForm, busyMap, testResult };
}

const BUILT_IN = ["gemini", "openai", "anthropic", "cloudflare"];

export default function CloudProvidersCard({ cloud }) {
  const { providers, loadError, loadProviders, activeId, edits, getField, setField, saveProvider, testProvider, activateProvider, deleteProvider, addCustom, customForm, setCustomForm, busyMap, testResult } = cloud;
  return (
    <Page
      desc="Kendi API anahtarınla internetteki bir modeli kullan. Açıkken mesajların o sağlayıcıya gider."
      actions={activeId !== "local" && <Button variant="primary" disabled={Boolean(busyMap["act:local"])} onClick={() => activateProvider("local")}>Yerel modele dön</Button>}
    >
      <Module id="cloud" sub={loadError ? "Okunamadı" : `${providers.length} sağlayıcı, ${providers.filter((p) => p.has_key).length} anahtar kayıtlı`}>
        <div data-setting="cloud-providers">
          {loadError && <Notice tone="danger" action={<Button onClick={loadProviders}>Yeniden dene</Button>}>Bulut bağlantıları okunamadı: {loadError}</Notice>}
          <Many items={providers} noun="sağlayıcı" text={(p) => `${p.name} ${p.model || ""}`} render={(p) => {
            const active = activeId === p.id;
            const tr = testResult[p.id];
            const edited = Object.keys(edits[p.id] || {}).length > 0;
            return (
              <details key={p.id} className="set-fold" open={active || undefined}>
                <summary>
                  <ModelBrandIcon name={`${p.provider} ${p.name}`} size={20} />
                  <span className="min-w-0 flex-1 truncate font-medium">{p.name}</span>
                  {active && <Mark state="on" />}
                  {edited && <span className="set-tag" data-tone="warn">Kaydedilmedi</span>}
                  <span className="set-item-meta">{active ? `Kullanılıyor: ${p.model}` : p.has_key ? `Anahtar var ${p.api_key_masked || ""}` : "Anahtar yok"}</span>
                </summary>
                <div className="set-form">
                  <Field label="Model" span={5}>
                    <input value={getField(p, "model", p.model || "")} onChange={(e) => setField(p.id, "model", e.target.value)} className="ui-input" />
                  </Field>
                  <Field label="API anahtarı" span={p.provider === "cloudflare" ? 4 : 5} hint={p.env_detected ? "Bilgisayarındaki ortam değişkeninden okundu." : ""}>
                    <input type="password" autoComplete="off" value={getField(p, "api_key", "")} onChange={(e) => setField(p.id, "api_key", e.target.value)} placeholder={p.has_key ? "Değiştirmek için yaz" : "Anahtarı yapıştır"} className="ui-input" />
                  </Field>
                  {p.provider === "cloudflare" && (
                    <Field label="Hesap kimliği" span={3}>
                      <input value={getField(p, "account_id", "")} onChange={(e) => setField(p.id, "account_id", e.target.value)} placeholder={p.has_account_id ? p.account_id_masked : "Account ID"} className="ui-input" />
                    </Field>
                  )}
                  {p.max_tokens !== undefined && (
                    <Field label="En uzun yanıt" span={4} hint="Token. Boşsa sağlayıcı belirler.">
                      <input type="number" min="0" step="1024" inputMode="numeric" value={getField(p, "max_tokens", p.max_tokens || "")} onChange={(e) => setField(p.id, "max_tokens", e.target.value)} placeholder="Sağlayıcı belirler" className="ui-input" />
                    </Field>
                  )}
                  <div className="set-actions">
                    <Button variant={edited ? "primary" : "secondary"} disabled={Boolean(busyMap[`save:${p.id}`]) || !edited} onClick={() => saveProvider(p)}>Kaydet</Button>
                    <Button disabled={Boolean(busyMap[`test:${p.id}`]) || !p.has_key} onClick={() => testProvider(p)}>{busyMap[`test:${p.id}`] ? "Deneniyor" : "Bağlantıyı dene"}</Button>
                    {!active && <Button disabled={Boolean(busyMap[`act:${p.id}`]) || !p.has_key} onClick={() => activateProvider(p.id)}>Bu modeli kullan</Button>}
                    {(p.has_key || !BUILT_IN.includes(p.id)) && <Button variant="danger" disabled={Boolean(busyMap[`del:${p.id}`])} onClick={() => deleteProvider(p.id)}>{BUILT_IN.includes(p.id) ? "Anahtarı sil" : "Sil"}</Button>}
                  </div>
                  {tr && <Notice tone={tr.ok ? "info" : "danger"}>{tr.ok ? `${tr.model} ${tr.latency_ms} ms içinde yanıt verdi: ${tr.reply}` : tr.error}</Notice>}
                </div>
              </details>
            );
          }} />
        </div>
      </Module>
      <Module id="cloud-other" sub="OpenAI ile uyumlu herhangi bir adres">
        <form className="set-form" data-setting="cloud-custom" onSubmit={(e) => { e.preventDefault(); addCustom(); }}>
          {[["id", "Kısa adı", "openrouter", 4], ["base_url", "Adresi", "https://openrouter.ai/api/v1", 8], ["model", "Model", "gpt-4o-mini", 4], ["api_key", "API anahtarı", "", 6]].map(([key, label, ph, span]) => (
            <Field key={key} label={label} span={span}>
              <input type={key === "api_key" ? "password" : "text"} autoComplete="off" value={customForm[key]} onChange={(e) => setCustomForm({ ...customForm, [key]: e.target.value })} placeholder={ph} className="ui-input" />
            </Field>
          ))}
          <div data-span={2} className="flex justify-end">
            <Button type="submit" variant="primary" className="!h-[34px]" disabled={Boolean(busyMap.custom) || !customForm.id.trim() || !customForm.base_url.trim()}>Ekle</Button>
          </div>
        </form>
      </Module>
    </Page>
  );
}
