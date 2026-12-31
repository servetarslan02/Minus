import React from "react";
import { Check, Copy, Radio, Terminal } from "lucide-react";
import { Badge, Button, FieldLabel, Panel } from "../ui.jsx";
import VsCodeOutputBox from "./VsCodeOutputBox.jsx";

export default function V4ProxyGatewayRow({
  endpoints,
  agents,
  origin,
  caps,
  agent,
  setAgent,
  lean,
  setLean,
  profile,
  copiedId,
  copyText,
}) {
  return (
    <div className="grid grid-cols-1 @3xl:grid-cols-12 gap-4">
      <Panel className="@3xl:col-span-5 p-4 space-y-3.5">
        <div className="flex items-center justify-between gap-2 min-h-[32px]">
          <div className="flex items-center gap-2.5 min-w-0">
            <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
              <Radio className="w-4 h-4 text-[var(--accent-text)]" />
            </span>
            <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
              API Geçidi & Protokoller
            </h3>
          </div>
          <Badge tone="success" className="shrink-0">Aktif</Badge>
        </div>
        <div className="space-y-1.5">
          {endpoints.map((ep) => {
            const full = `${origin}${ep.path}`;
            return (
              <div
                key={ep.path}
                className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[9.5px] font-mono font-semibold text-[var(--accent-text)]">
                      {ep.method}
                    </span>
                    <span className="text-[11px] font-mono truncate">{ep.path}</span>
                  </div>
                  <div className="text-[10px] text-[var(--text-muted)]">{ep.label}</div>
                </div>
                <button
                  type="button"
                  onClick={() => full && copyText(full, ep.path)}
                  disabled={!full}
                  aria-label={`Tam URL kopyala: ${ep.path}`}
                  className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer shrink-0 transition disabled:opacity-40"
                  title="Tam URL kopyala"
                >
                  {copiedId === ep.path ? (
                    <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
                  ) : (
                    <Copy className="w-3.5 h-3.5" />
                  )}
                </button>
              </div>
            );
          })}
        </div>
        {caps?.features?.length > 0 && (
          <div className="pt-1 flex flex-wrap gap-1.5">
            {caps.features.map((f) => (
              <span
                key={f}
                className="text-[10px] font-mono px-2 py-0.5 rounded-md bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-muted)]"
              >
                {f}
              </span>
            ))}
          </div>
        )}
      </Panel>

      <Panel className="@3xl:col-span-7 p-4 space-y-3.5 flex flex-col justify-between">
        <div className="space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
                <Terminal className="w-4 h-4 text-[var(--accent-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
                Dış Ajan Başlatıcı
              </h3>
            </div>
            <label className="inline-flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)] cursor-pointer select-none">
              <input
                type="checkbox"
                checked={lean}
                onChange={(e) => setLean(e.target.checked)}
                className="accent-[var(--accent)]"
              />
              Lean Mod (Az Bellek Kullan)
            </label>
          </div>

          <div className="grid grid-cols-2 @md:grid-cols-4 gap-2.5">
            {agents.map((a) => {
              const active = agent === a.id;
              return (
                <button
                  key={a.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setAgent(a.id)}
                  style={
                    active
                      ? { background: "var(--accent-soft)", borderColor: "var(--accent-border)" }
                      : undefined
                  }
                  className={`p-2.5 rounded-xl border text-left transition cursor-pointer ${
                    active
                      ? ""
                      : "border-[var(--border)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)]"
                  }`}
                >
                  <div className="text-[11.5px] font-semibold truncate">{a.label}</div>
                  <div className="text-[9.5px] font-mono text-[var(--text-muted)] truncate mt-0.5">
                    {a.protocol}
                  </div>
                </button>
              );
            })}
          </div>

          <div>
            <div className="flex items-center justify-between mb-2">
              <FieldLabel>PowerShell Başlatma Komutu</FieldLabel>
              <Button
                size="xs"
                variant="accentSoft"
                aria-label="PowerShell başlatma komutunu kopyala"
                disabled={!(profile?.powershell_command || profile?.powershell_snippet)}
                onClick={() => {
                  const cmd = profile?.powershell_command || profile?.powershell_snippet || "";
                  if (cmd) copyText(cmd, "ps_snippet");
                }}
                className="!h-8 !rounded-xl"
              >
                {copiedId === "ps_snippet" ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                Kopyala
              </Button>
            </div>
            <VsCodeOutputBox
              text={profile?.powershell_command || profile?.powershell_snippet || "Profil yükleniyor…"}
              language="powershell"
              label="PowerShell Komutu"
              maxHeightClass="max-h-48"
            />
          </div>
        </div>
        <div className="text-[10.5px] text-[var(--text-muted)]">
          {profile?.notes ||
            "Komutu herhangi bir PowerShell penceresinde çalıştırdığında seçili ajan doğrudan yerel Minus proxy üzerinden Qwen4 modelini kullanır."}
        </div>
      </Panel>
    </div>
  );
}
