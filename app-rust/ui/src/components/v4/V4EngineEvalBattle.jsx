import React from "react";
import { CheckCircle2, Play, Swords, XCircle } from "lucide-react";
import { Badge, Button, Panel } from "../ui.jsx";

export default function V4EngineEvalBattle({
  evalReport, runEval, battlePrompt, setBattlePrompt,
  battleRes, modelA, setModelA, modelB, setModelB,
  tempA, setTempA, tempB, setTempB, maxTokens, setMaxTokens,
  runBattle, busy,
}) {
  return (
    <>
      {/* Row 2: Quality Gate Eval */}
      <Panel className="p-4 space-y-3.5">
        <div className="flex items-center justify-between gap-2 min-h-[32px]">
          <div className="flex items-center gap-2.5 min-w-0">
            <span className="w-8 h-8 rounded-xl bg-[var(--success-soft)] border border-[var(--success-border)] flex items-center justify-center shrink-0">
              <CheckCircle2 className="w-4 h-4 text-[var(--success-text)]" />
            </span>
            <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
              Kalite Testleri
            </h3>
            {evalReport && (
              <Badge tone={evalReport.passed ? "success" : "danger"} className="shrink-0">
                {evalReport.passed ? "Tüm Kontroller Geçti" : "Hata Tespit Edildi"}
              </Badge>
            )}
          </div>
          <Button
            size="xs"
            variant="primary"
            disabled={busy.eval}
            onClick={runEval}
            className="!h-8 !rounded-xl shrink-0"
          >
            <Play className="w-3 h-3 fill-current" />
            {busy.eval ? "Test Ediliyor…" : "Testleri Çalıştır"}
          </Button>
        </div>

        {evalReport ? (
          <div className="space-y-3">
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-5 gap-3">
              {[
                {
                  label: "Araç İyileştirme",
                  val: `${evalReport.tool_healing_passed ?? 0}/${evalReport.tool_healing_total ?? 0}`,
                  ok: (evalReport.tool_healing_passed ?? 0) === (evalReport.tool_healing_total ?? 0),
                },
                {
                  label: "Hatalı Kod Bloğu",
                  val: String(evalReport.false_positive_code_blocks ?? 0),
                  ok: (evalReport.false_positive_code_blocks ?? 0) === 0,
                },
                {
                  label: "Hızlı Önbellek",
                  val: evalReport.prefix_cache_stable ? "Kararlı" : "Bozuk",
                  ok: Boolean(evalReport.prefix_cache_stable),
                },
                {
                  label: "Düşünce Akışı",
                  val: evalReport.thinking_stream_clean ? "Temiz" : "Sızıntı",
                  ok: Boolean(evalReport.thinking_stream_clean),
                },
                {
                  label: "Protokol Çevirisi",
                  val: evalReport.protocol_translation_clean ? "Geçti" : "Hatalı",
                  ok: Boolean(evalReport.protocol_translation_clean),
                },
              ].map((m) => (
                <div
                  key={m.label}
                  className="flex items-center justify-between gap-2 px-3 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] text-[11px]"
                >
                  <div>
                    <div className="text-[10.5px] text-[var(--text-muted)]">{m.label}</div>
                    <div className="font-mono font-semibold tabular mt-0.5">{m.val}</div>
                  </div>
                  {m.ok ? (
                    <CheckCircle2 className="w-4 h-4 text-[var(--success-text)] shrink-0" />
                  ) : (
                    <XCircle className="w-4 h-4 text-[var(--danger-text)] shrink-0" />
                  )}
                </div>
              ))}
            </div>
            {Array.isArray(evalReport.failures) && evalReport.failures.length > 0 && (
              <div className="p-3 rounded-xl bg-[var(--danger-soft)] border border-[var(--danger-border)] text-[11px] text-[var(--danger-text)] space-y-1">
                {evalReport.failures.map((f, i) => (
                  <div key={i} className="font-mono">• {f}</div>
                ))}
              </div>
            )}
          </div>
        ) : (
          <div className="text-[11px] text-[var(--text-muted)]">
            Sistem bağlantı, araç düzeltme, önbellek ve güvenlik kontrollerini tek tıkla çalıştır.
          </div>
        )}
      </Panel>

      {/* Row 3: Battle Mode */}
      <Panel className="p-4 space-y-3.5">
        <div className="flex items-center justify-between gap-2 min-h-[32px]">
          <div className="flex items-center gap-2.5 min-w-0">
            <span className="w-8 h-8 rounded-xl bg-[var(--warning-soft)] border border-[var(--warning-border)] flex items-center justify-center shrink-0">
              <Swords className="w-4 h-4 text-[var(--warning-text)]" />
            </span>
            <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate">
              Yan Yana Model Karşılaştırma
            </h3>
            {battleRes?.backend && (
              <Badge tone="info" className="shrink-0">{battleRes.backend}</Badge>
            )}
          </div>
          <Button
            size="xs"
            variant="primary"
            disabled={busy.battle}
            onClick={runBattle}
            className="!h-8 !rounded-xl shrink-0"
          >
            <Play className="w-3 h-3 fill-current" />
            {busy.battle ? "Yarıştırılıyor…" : "Karşılaştır"}
          </Button>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-12 gap-2.5">
          <input
            value={battlePrompt}
            onChange={(e) => setBattlePrompt(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && !busy.battle) runBattle(); }}
            placeholder="İki yapılandırmaya sorulacak test promptu…"
            className="sm:col-span-6 ui-input !h-9 !rounded-xl text-xs"
          />
          <input
            value={modelA}
            onChange={(e) => setModelA(e.target.value)}
            placeholder="Model A (boş = aktif)"
            className="sm:col-span-3 ui-input !h-9 !rounded-xl font-mono text-xs"
          />
          <input
            value={modelB}
            onChange={(e) => setModelB(e.target.value)}
            placeholder="Model B (boş = aktif)"
            className="sm:col-span-3 ui-input !h-9 !rounded-xl font-mono text-xs"
          />
        </div>
        <div className="grid grid-cols-3 sm:grid-cols-12 gap-2.5">
          <input
            type="number"
            min="0"
            max="2"
            step="0.1"
            value={tempA}
            onChange={(e) => setTempA(e.target.value)}
            placeholder="T(A)"
            title="Model A sıcaklığı (0.0 - 2.0)"
            className="sm:col-span-2 ui-input !h-8 !rounded-xl font-mono text-xs tabular"
          />
          <input
            type="number"
            min="0"
            max="2"
            step="0.1"
            value={tempB}
            onChange={(e) => setTempB(e.target.value)}
            placeholder="T(B)"
            title="Model B sıcaklığı (0.0 - 2.0)"
            className="sm:col-span-2 ui-input !h-8 !rounded-xl font-mono text-xs tabular"
          />
          <input
            type="number"
            min="1"
            max="32768"
            step="64"
            value={maxTokens}
            onChange={(e) => setMaxTokens(e.target.value)}
            placeholder="Max tok"
            title="Maksimum token (1 - 32768)"
            className="sm:col-span-2 ui-input !h-8 !rounded-xl font-mono text-xs tabular"
          />
        </div>

        {battleRes && (
          <div className="space-y-3">
            {battleRes.ok === false && battleRes.error && (
              <div className="p-3 rounded-xl bg-[var(--danger-soft)] border border-[var(--danger-border)] text-[11px] font-mono text-[var(--danger-text)]">
                {battleRes.error}
              </div>
            )}
            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              {[
                { label: "Model A", temp: String(tempA || "0.2"), data: battleRes.a },
                { label: "Model B", temp: String(tempB || "0.8"), data: battleRes.b },
              ].map((side) => {
                const hasError = Boolean(side.data?.error);
                const text =
                  side.data?.text ??
                  side.data?.choices?.[0]?.message?.content ??
                  side.data?.error ??
                  "(Yanıt boş — model sunucusunun açık olduğundan emin ol)";
                const usage = side.data?.usage;
                const ms = side.data?.ms;
                return (
                  <div
                    key={side.label}
                    className={`p-3.5 rounded-xl border space-y-2 ${
                      hasError
                        ? "bg-[var(--danger-soft)]/50 border-[var(--danger-border)]"
                        : "bg-[var(--bg-code)] border-[var(--border-subtle)]"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className={`text-[11px] font-semibold truncate ${hasError ? "text-[var(--danger-text)]" : "text-[var(--accent-text)]"}`}>
                        {side.label} · T={side.data?.temperature ?? side.temp}
                      </div>
                      <div className="flex items-center gap-1.5 shrink-0">
                        {side.data?.model && <Badge tone="neutral">{side.data.model}</Badge>}
                        {ms !== undefined && ms !== null && (
                          <Badge tone={hasError ? "danger" : "success"} className="tabular">{ms} ms</Badge>
                        )}
                        {usage?.completion_tokens !== undefined && (
                          <Badge tone="info" className="tabular">{usage.completion_tokens} tok</Badge>
                        )}
                      </div>
                    </div>
                    <pre className={`text-[11.5px] font-sans whitespace-pre-wrap leading-relaxed max-h-52 overflow-y-auto ${hasError ? "font-mono text-[var(--danger-text)]" : "text-[var(--text-primary)]"}`}>
                      {text}
                    </pre>
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </Panel>
    </>
  );
}
