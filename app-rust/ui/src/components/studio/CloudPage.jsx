import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useCallback, useEffect, useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { api } from "../../api.js";
import { Button } from "../ui.jsx";
import { Field, IconButton, PageActions, Row, Section, Tag } from "./StudioPrimitives.jsx";

function isSafeHttpUrl(raw) {
  try {
    const u = new URL(String(raw || "").trim());
    return u.protocol === "http:" || u.protocol === "https:";
  } catch {
    return false;
  }
}

const BUILT_IN = ["gemini", "openai", "anthropic", "cloudflare"];

export default function CloudPage({ onActivated, toast }) {
  const [providers, setProviders] = useState([]);
  const [activeId, setActiveId] = useState("local");
  const [edits, setEdits] = useState({});
  const [busyMap, setBusyMap] = useState({});
  const setBusyKey = (k, val) => setBusyMap((prev) => ({ ...prev, [k]: val }));
  const [testResult, setTestResult] = useState({});
  const [openId, setOpenId] = useState("");
  const [customOpen, setCustomOpen] = useState(false);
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
      if (d?.ok) toast?.(`${p.name} çalışıyor, ${d.latency_ms} ms`, "ok");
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
          id === "local" ? "Yerel modele dönüldü." : `${d.providers?.find((x) => x.id === id)?.name || id} kullanılıyor.`,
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
      title: "Sağlayıcıyı sil",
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
        toast?.(`${id} silindi`, "ok");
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

  const active = providers.find((p) => p.id === activeId);

  return (
    <>
      <PageActions>
        <Button size="md" variant="secondary" aria-expanded={customOpen} onClick={() => setCustomOpen((v) => !v)}><Plus className="w-4 h-4" /> Başka sağlayıcı</Button>
      </PageActions>

      <div className="st-engine">
        <div>
          <Tag tone={active ? "on" : "off"}>{active ? "Bulut kullanılıyor" : "Yerel model kullanılıyor"}</Tag>
          <strong>{active ? `${active.name}, ${active.model || "model seçilmedi"}` : "Yanıtlar bilgisayarındaki modelden geliyor"}</strong>
          <small>{active ? "Yazdıkların bu sağlayıcıya gönderilir." : "Bir sağlayıcıda “Kullan”a basınca sohbet buluta geçer."}</small>
        </div>
        {active && <Button size="md" variant="primary" disabled={Boolean(busyMap["act:local"])} onClick={() => activateProvider("local")}>Yerel modele dön</Button>}
      </div>

      {customOpen && (
        <Section title="Başka sağlayıcı ekle" desc="OpenAI ile uyumlu her adres olur: OpenRouter, Groq, kendi sunucun.">
          <div className="st-form">
            <Field label="Kısa ad"><input className="ui-input" value={customForm.id} onChange={(e) => setCustomForm({ ...customForm, id: e.target.value })} placeholder="openrouter" /></Field>
            <Field label="Model"><input className="ui-input" value={customForm.model} onChange={(e) => setCustomForm({ ...customForm, model: e.target.value })} placeholder="Model adı" /></Field>
            <Field label="Adres"><input className="ui-input" value={customForm.base_url} onChange={(e) => setCustomForm({ ...customForm, base_url: e.target.value })} placeholder="https://openrouter.ai/api/v1" /></Field>
            <Field label="API anahtarı"><input className="ui-input" type="password" autoComplete="off" value={customForm.api_key} onChange={(e) => setCustomForm({ ...customForm, api_key: e.target.value })} /></Field>
          </div>
          <div className="st-acts mt-4 justify-end">
            <Button size="md" variant="ghost" onClick={() => setCustomOpen(false)}>Vazgeç</Button>
            <Button size="md" variant="primary" disabled={Boolean(busyMap.custom)} onClick={addCustom}>Ekle</Button>
          </div>
        </Section>
      )}

      {loadError && (
        <div role="alert" className="st-note is-bad flex flex-wrap items-center justify-between gap-3">
          <span>Bulut bağlantıları okunamadı: {loadError}</span>
          <Button size="sm" variant="secondary" onClick={loadProviders}>Yeniden dene</Button>
        </div>
      )}

      <Section title="Sağlayıcılar">
        <div className="st-list">
          {providers.map((p) => {
            const isAct = activeId === p.id;
            const tr = testResult[p.id];
            const edited = Object.keys(edits[p.id] || {}).length > 0;
            const open = openId === p.id;
            const keyText = p.has_key ? `Anahtar ${p.api_key_masked || "kayıtlı"}${p.env_detected ? ", Windows ortamından" : ""}` : "Anahtar girilmedi";
            return (
              <Row
                key={p.id}
                title={<>{p.name}{isAct && <Tag tone="on">Kullanımda</Tag>}{edited && <Tag tone="warn">Kaydedilmedi</Tag>}</>}
                meta={[p.model, keyText].filter(Boolean).join(",  ")}
                right={
                  <>
                    <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpenId(open ? "" : p.id)}>{open ? "Kapat" : p.has_key ? "Düzenle" : "Anahtar gir"}</Button>
                    {p.has_key && !isAct && <Button size="sm" variant="secondary" disabled={Boolean(busyMap[`act:${p.id}`])} onClick={() => activateProvider(p.id)}>Kullan</Button>}
                  </>
                }
              >
                {open && (
                  <div className="pt-4 pb-2">
                    <div className="st-form">
                      <Field label="Model"><input className="ui-input" value={getField(p, "model", p.model || "")} onChange={(e) => setField(p.id, "model", e.target.value)} placeholder="Model adı" /></Field>
                      <Field label="API anahtarı"><input className="ui-input" type="password" autoComplete="off" value={getField(p, "api_key", "")} onChange={(e) => setField(p.id, "api_key", e.target.value)} placeholder={p.has_key ? "Değiştirmek için yenisini yaz" : "Anahtarı yapıştır"} /></Field>
                      {p.provider === "cloudflare" && <Field label="Hesap kimliği (Account ID)"><input className="ui-input" value={getField(p, "account_id", "")} onChange={(e) => setField(p.id, "account_id", e.target.value)} placeholder={p.has_account_id ? p.account_id_masked : ""} /></Field>}
                      {p.max_tokens !== undefined && <Field label="En uzun yanıt (token)"><input className="ui-input" type="number" min="0" step="1024" value={getField(p, "max_tokens", p.max_tokens || "")} onChange={(e) => setField(p.id, "max_tokens", e.target.value)} placeholder="Sağlayıcı belirler" /></Field>}
                    </div>
                    {tr && <p className={`st-note mt-3 ${tr.ok ? "" : "is-bad"}`}>{tr.ok ? `${tr.model} ${tr.latency_ms} ms içinde yanıtladı: ${tr.reply}` : tr.error}</p>}
                    <div className="st-acts mt-4">
                      {(p.has_key || !BUILT_IN.includes(p.id)) && <IconButton danger icon={Trash2} label={BUILT_IN.includes(p.id) ? "Anahtarı sil" : "Sağlayıcıyı sil"} disabled={Boolean(busyMap[`del:${p.id}`])} onClick={() => deleteProvider(p.id)} />}
                      <span className="flex-1" />
                      <Button size="md" variant="secondary" disabled={Boolean(busyMap[`test:${p.id}`]) || !p.has_key} onClick={() => testProvider(p)}>{busyMap[`test:${p.id}`] ? "Deneniyor…" : "Bağlantıyı dene"}</Button>
                      <Button size="md" variant="primary" disabled={Boolean(busyMap[`save:${p.id}`]) || !edited} onClick={() => saveProvider(p)}>Kaydet</Button>
                    </div>
                  </div>
                )}
              </Row>
            );
          })}
        </div>
      </Section>
    </>
  );
}
