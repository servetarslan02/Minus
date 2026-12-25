import React from "react";
import { Badge, Button, FieldLabel, Panel } from "../ui.jsx";

export default function V4RagEmbedConfigCard({
  embedCfg,
  setEmbedCfg,
  embedTest,
  stats,
  busy,
  testEmbedCfg,
  saveEmbedCfg,
}) {
  return (
    <Panel className="p-4 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <Badge
            tone={
              ["auto", "gemini", "cloudflare", "cloud"].includes(embedCfg.provider)
                ? "success"
                : embedCfg.provider === "local" && stats?.embed_server_running
                ? "info"
                : "neutral"
            }
          >
            {embedCfg.provider === "auto"
              ? "Otomatik Bulut (Gemini → CF)"
              : embedCfg.provider === "gemini"
              ? "Gemini Bulut"
              : embedCfg.provider === "cloudflare"
              ? "Cloudflare Workers AI"
              : embedCfg.provider === "cloud"
              ? "Özel Bulut API"
              : embedCfg.provider === "local"
              ? "Yerel GGUF (:18084)"
              : "Devre Dışı (Hafif FTS5)"}
          </Badge>
          <Badge tone={embedCfg.gemini_env_keys_count > 0 ? "success" : "neutral"}>
            Gemini: {embedCfg.gemini_env_keys_count} anahtar
          </Badge>
          <Badge tone={embedCfg.cloudflare_env_ready ? "success" : "neutral"}>
            Cloudflare: {embedCfg.cloudflare_env_ready ? "Hazır" : "Yok"}
          </Badge>
          <h3 className="text-xs font-semibold">Embedding Kaynağı</h3>
        </div>
        <div className="flex items-center gap-1.5">
          <Button size="xs" variant="secondary" disabled={busy.embedTest} onClick={testEmbedCfg}>
            {busy.embedTest ? "Test Ediliyor…" : "Test Et"}
          </Button>
          <Button size="xs" variant="primary" disabled={busy.embedCfg} onClick={saveEmbedCfg}>
            Ayarları Kaydet
          </Button>
        </div>
      </div>

      {embedTest && (
        <div className="flex flex-wrap items-center gap-2 text-[11px] font-mono px-2.5 py-1.5 rounded-lg bg-[var(--bg-code)] border border-[var(--border-subtle)]">
          <Badge tone={embedTest.gemini?.ok ? "success" : "danger"}>
            Gemini: {embedTest.gemini?.ok ? `${embedTest.gemini.dim}d · ${embedTest.gemini.latency_ms}ms · #${embedTest.gemini.key_index_used}/${embedTest.gemini.keys_found}` : (embedTest.gemini?.error || "Hata")}
          </Badge>
          <Badge tone={embedTest.cloudflare?.ok ? "success" : "danger"}>
            Cloudflare: {embedTest.cloudflare?.ok ? `${embedTest.cloudflare.dim}d · ${embedTest.cloudflare.latency_ms}ms` : (embedTest.cloudflare?.error || "Hata")}
          </Badge>
          <span className="text-[var(--text-muted)]">Aktif: {embedTest.active_provider}</span>
        </div>
      )}

      <div className="grid grid-cols-1 md:grid-cols-12 gap-2.5">
        <div className="md:col-span-4">
          <FieldLabel>Sağlayıcı Modu</FieldLabel>
          <select
            value={embedCfg.provider}
            onChange={(e) => setEmbedCfg((p) => ({ ...p, provider: e.target.value }))}
            className="w-full ui-input text-xs"
          >
            <option value="auto">Otomatik Bulut · Gemini + Cloudflare (Önerilen)</option>
            <option value="gemini">Yalnızca Gemini (gemini-embedding-001)</option>
            <option value="cloudflare">Yalnızca Cloudflare (@cf/baai/bge-m3)</option>
            <option value="cloud">Özel OpenAI-Uyumlu Bulut API</option>
            <option value="local">Yerel BGE GGUF (CPU :18084)</option>
            <option value="disabled">Devre Dışı (Sadece FTS5)</option>
          </select>
        </div>

        {["auto", "gemini"].includes(embedCfg.provider) && (
          <div className="md:col-span-4">
            <FieldLabel>Gemini Modeli</FieldLabel>
            <input
              value={embedCfg.model}
              onChange={(e) => setEmbedCfg((p) => ({ ...p, model: e.target.value }))}
              placeholder="gemini-embedding-001"
              className="w-full ui-input font-mono text-xs"
            />
          </div>
        )}

        {["auto", "cloudflare"].includes(embedCfg.provider) && (
          <div className="md:col-span-4">
            <FieldLabel>Cloudflare Modeli</FieldLabel>
            <input
              value={embedCfg.cf_model}
              onChange={(e) => setEmbedCfg((p) => ({ ...p, cf_model: e.target.value }))}
              placeholder="@cf/baai/bge-m3"
              className="w-full ui-input font-mono text-xs"
            />
          </div>
        )}

        {embedCfg.provider === "cloud" && (
          <>
            <div className="md:col-span-4">
              <FieldLabel>API Endpoint URL</FieldLabel>
              <input
                value={embedCfg.api_url}
                onChange={(e) => setEmbedCfg((p) => ({ ...p, api_url: e.target.value }))}
                placeholder="https://.../v1/embeddings"
                className="w-full ui-input font-mono text-xs"
              />
            </div>
            <div className="md:col-span-2">
              <FieldLabel>Model</FieldLabel>
              <input
                value={embedCfg.model}
                onChange={(e) => setEmbedCfg((p) => ({ ...p, model: e.target.value }))}
                placeholder="gemini-embedding-001"
                className="w-full ui-input font-mono text-xs"
              />
            </div>
            <div className="md:col-span-3">
              <FieldLabel>
                API Anahtarı {embedCfg.has_api_key ? `(${embedCfg.api_key_masked})` : ""}
              </FieldLabel>
              <input
                type="password"
                value={embedCfg.api_key}
                onChange={(e) => setEmbedCfg((p) => ({ ...p, api_key: e.target.value }))}
                placeholder={embedCfg.has_api_key ? "Değiştirmek için yazın…" : "API key yapıştırın"}
                className="w-full ui-input font-mono text-xs"
              />
            </div>
            <div className="md:col-span-12 flex flex-wrap items-center gap-1.5 text-[11px]">
              <span className="text-[var(--text-muted)]">Hazır profiller:</span>
              {[
                {
                  label: "Gemini",
                  url: "https://generativelanguage.googleapis.com/v1beta/openai/embeddings",
                  model: "gemini-embedding-001",
                },
                {
                  label: "OpenAI",
                  url: "https://api.openai.com/v1/embeddings",
                  model: "text-embedding-3-small",
                },
                {
                  label: "OpenRouter",
                  url: "https://openrouter.ai/api/v1/embeddings",
                  model: "openai/text-embedding-3-small",
                },
              ].map((pr) => (
                <button
                  key={pr.label}
                  type="button"
                  onClick={() => setEmbedCfg((p) => ({ ...p, api_url: pr.url, model: pr.model }))}
                  className="px-2 py-0.5 rounded-md border border-[var(--border)] bg-[var(--bg-code)] hover:border-[var(--accent-border)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition"
                >
                  {pr.label}
                </button>
              ))}
            </div>
          </>
        )}
      </div>
    </Panel>
  );
}
