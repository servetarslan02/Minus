import React from "react";
import { Cpu } from "lucide-react";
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
  const isCloud = embedCfg.provider === "cloud";
  return (
    <Panel className="p-4 space-y-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2 min-h-[32px]">
        <div className="flex flex-wrap items-center gap-2">
          <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
            <Cpu className="w-4 h-4 text-[var(--accent-text)]" />
          </span>
          <h3 className="text-xs font-semibold text-[var(--text-primary)]">Anlam Arama (Embedding) Kaynağı</h3>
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
              ? "Yerel Model (:18084)"
              : "Kapalı (Yalnızca Kelime Arama)"}
          </Badge>
          <Badge tone={embedCfg.gemini_env_keys_count > 0 ? "success" : "neutral"} className="tabular">
            Gemini: {embedCfg.gemini_env_keys_count} anahtar
          </Badge>
          <Badge tone={embedCfg.cloudflare_env_ready ? "success" : "neutral"}>
            Cloudflare: {embedCfg.cloudflare_env_ready ? "Hazır" : "Yok"}
          </Badge>
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <Button
            size="xs"
            variant="secondary"
            disabled={busy.embedTest}
            onClick={testEmbedCfg}
            className="!h-8 !rounded-xl"
          >
            {busy.embedTest ? "Test Ediliyor…" : "Test Et"}
          </Button>
          <Button
            size="xs"
            variant="primary"
            disabled={busy.embedCfg}
            onClick={saveEmbedCfg}
            className="!h-8 !rounded-xl"
          >
            Ayarları Kaydet
          </Button>
        </div>
      </div>

      {embedTest && (
        <div className="flex flex-wrap items-center gap-2 text-[11px] font-mono tabular px-3 py-2 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]">
          {embedTest.configured_mode === "disabled" && (
            <Badge tone="neutral">{embedTest.message || "Anlam arama kapalı (yalnızca kelime arama aktif)"}</Badge>
          )}
          {embedTest.custom && (
            <Badge tone={embedTest.custom.ok ? "success" : "danger"}>
              Özel API: {embedTest.custom.ok ? `${embedTest.custom.dim}d · ${embedTest.custom.latency_ms}ms` : (embedTest.custom.error || "Hata")}
            </Badge>
          )}
          {embedTest.local && (
            <Badge tone={embedTest.local.ok ? "success" : "danger"}>
              Yerel Model: {embedTest.local.ok ? `${embedTest.local.dim}d · ${embedTest.local.latency_ms}ms` : (embedTest.local.error || "Hata")}
            </Badge>
          )}
          {embedTest.gemini && (
            <Badge tone={embedTest.gemini.ok ? "success" : "danger"}>
              Gemini: {embedTest.gemini.ok ? `${embedTest.gemini.dim}d · ${embedTest.gemini.latency_ms}ms · ${embedTest.gemini.keys_working}/${embedTest.gemini.keys_found} anahtar` : (embedTest.gemini.error || "Hata")}
            </Badge>
          )}
          {embedTest.cloudflare && (
            <Badge tone={embedTest.cloudflare.ok ? "success" : "danger"}>
              Cloudflare: {embedTest.cloudflare.ok ? `${embedTest.cloudflare.dim}d · ${embedTest.cloudflare.latency_ms}ms · ${embedTest.cloudflare.keys_working}/${embedTest.cloudflare.keys_found} anahtar` : (embedTest.cloudflare.error || "Hata")}
            </Badge>
          )}
          <span className="text-[var(--text-muted)]">Aktif: {embedTest.active_provider}</span>
        </div>
      )}

      <div className="grid grid-cols-1 @xl:grid-cols-12 gap-3">
        <div className={isCloud ? "@xl:col-span-3" : "@xl:col-span-4"}>
          <FieldLabel>Sağlayıcı Modu</FieldLabel>
          <select
            value={embedCfg.provider}
            onChange={(e) => setEmbedCfg((p) => ({ ...p, provider: e.target.value }))}
            className="w-full ui-input !h-9 !py-0 !rounded-xl text-xs truncate"
          >
            <option value="auto">Otomatik Bulut · Gemini + Cloudflare (Önerilen)</option>
            <option value="gemini">Yalnızca Gemini (gemini-embedding-2)</option>
            <option value="cloudflare">Yalnızca Cloudflare (@cf/qwen/qwen3-embedding-0.6b)</option>
            <option value="cloud">Özel OpenAI-Uyumlu Bulut API</option>
            <option value="local">Yerel Model (CPU :18084)</option>
            <option value="disabled">Kapalı (Yalnızca Kelime Arama)</option>
          </select>
        </div>

        {["auto", "gemini"].includes(embedCfg.provider) && (
          <div className="@xl:col-span-4">
            <FieldLabel>Gemini Modeli</FieldLabel>
            <input
              value={embedCfg.model}
              onChange={(e) => setEmbedCfg((p) => ({ ...p, model: e.target.value }))}
              placeholder="gemini-embedding-2"
              className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
            />
          </div>
        )}

        {["auto", "cloudflare"].includes(embedCfg.provider) && (
          <div className="@xl:col-span-4">
            <FieldLabel>Cloudflare Modeli</FieldLabel>
            <input
              value={embedCfg.cf_model}
              onChange={(e) => setEmbedCfg((p) => ({ ...p, cf_model: e.target.value }))}
              placeholder="@cf/qwen/qwen3-embedding-0.6b"
              className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
            />
          </div>
        )}

        {isCloud && (
          <>
            <div className="@xl:col-span-4">
              <FieldLabel>API Endpoint URL</FieldLabel>
              <input
                value={embedCfg.api_url}
                onChange={(e) => setEmbedCfg((p) => ({ ...p, api_url: e.target.value }))}
                placeholder="https://.../v1/embeddings"
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
              />
            </div>
            <div className="@xl:col-span-2">
              <FieldLabel>Model</FieldLabel>
              <input
                value={embedCfg.model}
                onChange={(e) => setEmbedCfg((p) => ({ ...p, model: e.target.value }))}
                placeholder="gemini-embedding-2"
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
              />
            </div>
            <div className="@xl:col-span-3">
              <FieldLabel>
                API Anahtarı {embedCfg.has_api_key ? `(${embedCfg.api_key_masked})` : ""}
              </FieldLabel>
              <input
                type="password"
                value={embedCfg.api_key}
                onChange={(e) => setEmbedCfg((p) => ({ ...p, api_key: e.target.value }))}
                placeholder={embedCfg.has_api_key ? "Değiştirmek için yazın…" : "API key yapıştırın"}
                className="w-full ui-input !h-9 !rounded-xl font-mono text-xs"
              />
            </div>
            <div className="@xl:col-span-12 flex flex-wrap items-center gap-1.5 text-[11px]">
              <span className="text-[var(--text-muted)]">Hazır profiller:</span>
              {[
                {
                  label: "Gemini",
                  url: "https://generativelanguage.googleapis.com/v1beta/openai/embeddings",
                  model: "gemini-embedding-2",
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
                  className="h-7 px-2.5 rounded-lg border border-[var(--border)] bg-[var(--bg-code)] hover:border-[var(--accent-border)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition"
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
