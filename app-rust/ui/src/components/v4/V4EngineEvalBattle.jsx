import React from "react";
import { CheckCircle2, Play, Swords, XCircle } from "lucide-react";
import { Badge, Button, Panel } from "../ui.jsx";

export default function V4EngineEvalBattle({
  evalReport, runEval, battlePrompt, setBattlePrompt,
  battleRes, modelA, setModelA, modelB, setModelB, runBattle, busy,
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
              Kalite Kapısı (Eval Suite)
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
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
              {[
                {
                  label: "Araç İyileştirme",
                  val: `${evalReport.tool_healing_passed ?? 0}/${evalReport.tool_healing_total ?? 0}`,
                  ok: (evalReport.tool_healing_passed ?? 0) === (evalReport.tool_healing_total ?? 0),
                },
                {
                  label: "Yanlış Pozitif Kod",
                  val: String(evalReport.false_positive_code_blocks ?? 0),
                  ok: (evalReport.false_positive_code_blocks ?? 0) === 0,
                },
                {
                  label: "Prefix Cache",
                  val: evalReport.prefix_cache_stable ? "Kararlı" : "Bozuk",
                  ok: Boolean(evalReport.prefix_cache_stable),
                },
                {
                  label: "Thinking Akışı",
                  val: evalReport.thinking_stream_clean ? "Temiz" : "Sızıntı",
                  ok: Boolean(evalReport.thinking_stream_clean),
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
            Çekirdek protokol, araç iyileştirme, önbellek ve güvenlik testlerini tek tıkla doğrula.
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
              Battle Mode (A/B Yan Yana Karşılaştırma)
            </h3>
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
            placeholder="Model A (boş = aktif, T=0.2)"
            className="sm:col-span-3 ui-input !h-9 !rounded-xl font-mono text-xs"
          />
          <input
            value={modelB}
            onChange={(e) => setModelB(e.target.value)}
            placeholder="Model B (boş = aktif, T=0.8)"
            className="sm:col-span-3 ui-input !h-9 !rounded-xl font-mono text-xs"
          />
        </div>

        {battleRes && (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
            {[
              { label: "Yanıt A (Hassas)", temp: "0.2", data: battleRes.a },
              { label: "Yanıt B (Yaratıcı)", temp: "0.8", data: battleRes.b },
            ].map((side) => {
              const text =
                side.data?.text ??
                side.data?.choices?.[0]?.message?.content ??
                side.data?.error ??
                "(Yanıt boş — model sunucusunun açık olduğundan emin ol)";
              const usage = side.data?.usage;
              return (
                <div
                  key={side.label}
                  className="p-3.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)] space-y-2"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="text-[11px] font-semibold text-[var(--accent-text)] truncate">
                      {side.label} · T={side.data?.temperature ?? side.temp}
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      {side.data?.model && <Badge tone="neutral">{side.data.model}</Badge>}
                      {usage?.completion_tokens !== undefined && (
                        <Badge tone="info" className="tabular">{usage.completion_tokens} tok</Badge>
                      )}
                    </div>
                  </div>
                  <pre className="text-[11.5px] font-sans whitespace-pre-wrap leading-relaxed max-h-52 overflow-y-auto text-[var(--text-primary)]">
                    {text}
                  </pre>
                </div>
              );
            })}
          </div>
        )}
      </Panel>
    </>
  );
}
