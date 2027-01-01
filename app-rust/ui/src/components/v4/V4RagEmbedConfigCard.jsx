import React from "react";
import { Button } from "../ui.jsx";
import { Field, Module, Notice } from "../settings/kit.jsx";

const PROVIDERS = [
  ["auto", "Otomatik: Gemini, olmazsa Cloudflare"],
  ["gemini", "Gemini"],
  ["cloudflare", "Cloudflare"],
  ["cloud", "Başka bir API (OpenAI uyumlu)"],
  ["local", "Bu bilgisayarda"],
  ["disabled", "Kapalı, yalnız kelimeyle ara"],
];
const PRESETS = [
  { label: "Gemini", url: "https://generativelanguage.googleapis.com/v1beta/openai/embeddings", model: "gemini-embedding-2" },
  { label: "OpenAI", url: "https://api.openai.com/v1/embeddings", model: "text-embedding-3-small" },
  { label: "OpenRouter", url: "https://openrouter.ai/api/v1/embeddings", model: "openai/text-embedding-3-small" },
];

function TestResult({ test }) {
  const rows = [["Özel API", test.custom], ["Bu bilgisayar", test.local], ["Gemini", test.gemini], ["Cloudflare", test.cloudflare]].filter(([, r]) => r);
  if (test.configured_mode === "disabled" || !rows.length) return <Notice>{test.message || "Anlam araması kapalı, yalnız kelimeyle aranıyor."}</Notice>;
  return rows.map(([name, r]) => (
    <Notice key={name} tone={r.ok ? "info" : "danger"}>
      {name}: {r.ok ? `${r.latency_ms} ms içinde yanıt verdi${r.keys_found ? `, ${r.keys_found} anahtardan ${r.keys_working} tanesi çalışıyor` : ""}.` : r.error || "Yanıt vermedi."}
    </Notice>
  ));
}

export default function V4RagEmbedConfigCard({ embedCfg, setEmbedCfg, embedTest, busy, testEmbedCfg, saveEmbedCfg, changed, source, children }) {
  const { provider } = embedCfg;
  const input = (key, label, span, more) => (
    <Field wide label={label} span={span}>
      <input value={embedCfg[key]} onChange={(e) => setEmbedCfg((p) => ({ ...p, [key]: e.target.value }))} className="ui-input" {...more} />
    </Field>
  );
  const keys = provider === "auto" || provider === "gemini" || provider === "cloudflare";
  return (
    <Module
      id="docs-source"
      sub={source}
      badge={changed && <span className="set-tag" data-tone="warn">Kaydedilmedi</span>}
      actions={
        <>
          <Button disabled={busy.embedTest || changed} title={changed ? "Önce kaydet" : undefined} onClick={testEmbedCfg}>{busy.embedTest ? "Deneniyor" : "Dene"}</Button>
          <Button variant="primary" disabled={busy.embedCfg || !changed} onClick={saveEmbedCfg}>Kaydet</Button>
        </>
      }
    >
      <div className="set-form" data-setting="embed">
        <Field wide label="Kaynak" span={provider === "auto" ? 4 : 6} hint={keys ? `Gemini: ${embedCfg.gemini_env_keys_count || "yok"}${embedCfg.gemini_env_keys_count ? " anahtar" : ""}. Cloudflare: ${embedCfg.cloudflare_env_ready ? "hazır" : "yok"}.` : ""}>
          <select value={provider} onChange={(e) => setEmbedCfg((p) => ({ ...p, provider: e.target.value }))} className="ui-input">
            {PROVIDERS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
        </Field>
        {(provider === "auto" || provider === "gemini") && input("model", "Gemini modeli", provider === "auto" ? 4 : 6)}
        {(provider === "auto" || provider === "cloudflare") && input("cf_model", "Cloudflare modeli", provider === "auto" ? 4 : 6)}
        {provider === "cloud" && (
          <>
            <div data-span={6} className="set-actions">
              {PRESETS.map((p) => <Button key={p.label} variant="ghost" onClick={() => setEmbedCfg((c) => ({ ...c, api_url: p.url, model: p.model }))}>{p.label}</Button>)}
            </div>
            {input("api_url", "Adres", 6)}
            {input("model", "Model", 3)}
            {input("api_key", "API anahtarı", 3, { type: "password", autoComplete: "off", placeholder: embedCfg.has_api_key ? embedCfg.api_key_masked || "Kayıtlı" : "Anahtarı yapıştır" })}
          </>
        )}
      </div>
      {embedTest && <div className="flex flex-col gap-2 pt-3"><TestResult test={embedTest} /></div>}
      {children}
    </Module>
  );
}
