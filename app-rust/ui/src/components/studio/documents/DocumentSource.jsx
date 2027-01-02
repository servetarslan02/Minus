import React, { useEffect, useState } from "react";
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import { Field, PageActions, Row, Section, Tag } from "../common/StudioPrimitives.jsx";

const KEYS = ["provider", "api_url", "model", "cf_model"];
const READY_MADE = [
  { label: "Gemini", url: "https://generativelanguage.googleapis.com/v1beta/openai/embeddings", model: "gemini-embedding-2" },
  { label: "OpenAI", url: "https://api.openai.com/v1/embeddings", model: "text-embedding-3-small" },
  { label: "OpenRouter", url: "https://openrouter.ai/api/v1/embeddings", model: "openai/text-embedding-3-small" },
];
const PARTS = [["gemini", "Gemini"], ["cloudflare", "Cloudflare"], ["custom", "Özel API"], ["local", "Bu bilgisayardaki model"]];

/** Belgelerin anlamına göre aranmasını sağlayan modelin nerede çalışacağı. */
export default function DocumentSource({ stats, config, loadStats, toast }) {
  const [form, setForm] = useState(null);
  const [test, setTest] = useState(null);
  const [busy, setBusy] = useState({});
  useEffect(() => {
    if (config) setForm({ ...Object.fromEntries(KEYS.map((k) => [k, config[k] || ""])), api_key: "" });
  }, [config]);
  if (!form) return null;
  const set = (patch) => setForm((f) => ({ ...f, ...patch }));
  const changed = Boolean(form.api_key) || KEYS.some((k) => form[k] !== (config[k] || ""));

  const save = async () => {
    setBusy((b) => ({ ...b, save: true }));
    try {
      const r = await api("/api/rag/embed/config", { method: "POST", body: JSON.stringify(form) });
      if (!r.ok) return toast?.(r.error || "Kaydedilemedi.", "err");
      toast?.("Arama kaynağı kaydedildi.");
      await loadStats();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, save: false }));
    }
  };
  const tryIt = async () => {
    setBusy((b) => ({ ...b, test: true }));
    try {
      setTest(await api("/api/rag/embed/test", { method: "POST" }));
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, test: false }));
    }
  };
  const toggleEmbedServer = async () => {
    const action = stats?.embed_server_running ? "stop" : "start";
    setBusy((b) => ({ ...b, embed: true }));
    try {
      const r = await api("/api/rag/embed/control", {
        method: "POST",
        body: JSON.stringify({ action }),
      });
      toast?.(
        r.ok === false
          ? r.error || "İşlem başarısız"
          : action === "start"
          ? "Anlam arama sunucusu başlatıldı."
          : "Anlam arama sunucusu durduruldu.",
        r.ok === false ? "err" : "ok"
      );
      await loadStats();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, embed: false }));
    }
  };


  const local = Boolean(stats?.embed_server_running);
  const gemini = stats?.gemini_env_keys_count > 0;
  const cloud = { auto: gemini || stats?.cloudflare_env_ready, gemini, cloudflare: stats?.cloudflare_env_ready, cloud: stats?.embed_has_key }[config.provider];
  const status = local ? "Bu bilgisayarda çalışıyor" : cloud ? "İnternetten çalışıyor" : "Kapalı, yalnız kelimeyle aranıyor";
  return (
    <>
      <PageActions>
        <Button size="md" variant="secondary" disabled={busy.test || changed} title={changed ? "Önce kaydet" : undefined} onClick={tryIt}>{busy.test ? "Deneniyor…" : "Dene"}</Button>
        <Button size="md" variant="primary" disabled={busy.save || !changed} onClick={save}>{busy.save ? "Kaydediliyor…" : "Kaydet"}</Button>
      </PageActions>
      <Section title="Anlamına göre arama" desc="Kelimesi aynı olmasa da konuyla ilgili yerleri bulur. Bunun için küçük bir model gerekir; nerede çalışacağını seç." right={<Tag tone={local || cloud ? "on" : "off"}>{status}</Tag>}>
        <div className="st-form">
          <Field label="Kaynak" className={["auto", "disabled", "local"].includes(form.provider) ? "is-full max-w-[420px]" : ""}>
            <select className="ui-input" value={form.provider} onChange={(e) => set({ provider: e.target.value })}>
              <option value="auto">Otomatik (önerilen)</option>
              <option value="gemini">Gemini</option>
              <option value="cloudflare">Cloudflare</option>
              <option value="cloud">Özel API</option>
              <option value="local">Bu bilgisayardaki model</option>
              <option value="disabled">Kapalı, yalnız kelimeyle ara</option>
            </select>
          </Field>
          {["auto", "gemini"].includes(form.provider) && <Field label="Gemini modeli"><input className="ui-input" value={form.model} onChange={(e) => set({ model: e.target.value })} placeholder="gemini-embedding-2" /></Field>}
          {["auto", "cloudflare"].includes(form.provider) && <Field label="Cloudflare modeli"><input className="ui-input" value={form.cf_model} onChange={(e) => set({ cf_model: e.target.value })} placeholder="@cf/qwen/qwen3-embedding-0.6b" /></Field>}
          {form.provider === "cloud" && (
            <>
              <Field label="Model"><input className="ui-input" value={form.model} onChange={(e) => set({ model: e.target.value })} placeholder="text-embedding-3-small" /></Field>
              <Field label="Adres" className="is-full"><input className="ui-input" value={form.api_url} onChange={(e) => set({ api_url: e.target.value })} placeholder="https://…/v1/embeddings" /></Field>
              <Field label="Anahtar" hint={config.has_api_key ? `Kayıtlı: ${config.api_key_masked}` : undefined} className="is-full"><input type="password" className="ui-input" value={form.api_key} onChange={(e) => set({ api_key: e.target.value })} placeholder={config.has_api_key ? "Değiştirmek için yaz" : "API anahtarını yapıştır"} /></Field>
              <div className="is-full st-acts text-[13px] text-[var(--text-secondary)]">
                Hazır adresler:
                {READY_MADE.map((p) => <Button key={p.label} size="sm" variant="secondary" onClick={() => set({ api_url: p.url, model: p.model })}>{p.label}</Button>)}
              </div>
            </>
          )}
        </div>
      </Section>
      {test && (
        <Section title="Deneme sonucu">
          {test.configured_mode === "disabled" && <p className="text-[var(--text-secondary)]">{test.message || "Anlam araması kapalı; yalnız kelimeyle aranıyor."}</p>}
          <div className="st-list">
            {PARTS.filter(([k]) => test[k]).map(([k, label]) => (
              <Row key={k} title={label} meta={test[k].ok ? `${test[k].latency_ms} ms içinde yanıt verdi${test[k].keys_found ? `, ${test[k].keys_found} anahtarın ${test[k].keys_working} tanesi çalışıyor` : ""}` : test[k].error || "Yanıt vermedi"} right={<Tag tone={test[k].ok ? "on" : "bad"}>{test[k].ok ? "Çalışıyor" : "Çalışmıyor"}</Tag>} />
            ))}
          </div>
        </Section>
      )}
      <div className="st-list">
        <Row title="Bilgisayardaki arama modeli" desc="İnternet yokken de anlamına göre arar; biraz bellek kullanır." meta={stats?.embed_model ? stats.embed_model.split(/[\\/]/).pop() : undefined} right={<><Tag tone={local ? "on" : "off"}>{local ? "Çalışıyor" : "Kapalı"}</Tag><Button size="md" variant="secondary" disabled={busy.embed} onClick={toggleEmbedServer}>{local ? "Durdur" : "Başlat"}</Button></>} />
      </div>
    </>
  );
}
