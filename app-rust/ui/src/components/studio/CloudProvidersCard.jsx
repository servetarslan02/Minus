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

  return { providers, activeId, edits, getField, setField, saveProvider, testProvider, activateProvider, deleteProvider, addCustom, customForm, setCustomForm, busyMap, testResult };
}

const BUILT_IN = ["gemini", "openai", "anthropic", "cloudflare"];

export default function CloudProvidersCard({ cloud }) {
  const { providers, activeId, edits, getField, setField, saveProvider, testProvider, activateProvider, deleteProvider, addCustom, customForm, setCustomForm, busyMap, testResult } = cloud;
  return (
    <Page
      desc="Kendi API anahtarınla internetteki bir modeli kullan. Açıkken mesajların o sağlayıcıya gider."
      actions={activeId !== "local" && <Button variant="primary" disabled={Boolean(busyMap["act:local"])} onClick={() => activateProvider("local")}>Yerel modele dön</Button>}
    >
      <Module id="cloud" sub={`${providers.length} sağlayıcı, ${providers.filter((p) => p.has_key).length} anahtar kayıtlı`}>
        <div data-setting="cloud-providers">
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
