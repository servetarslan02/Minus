import React from "react";
import { AlertTriangle, CheckCircle2, ChevronRight, FileDiff, GitBranch, Layers, RotateCcw, Zap } from "lucide-react";
import MarkdownBlock from "../MarkdownBlock.jsx";
import { StatusDot } from "../ui.jsx";
import { formatDuration, extractPlainText, groupAssistantBlocks } from "../../utils/chatHelpers.js";
import { extractSessionFileChanges } from "../../utils/floatingDockLayout.js";
import { LiveElapsed, CopyBtn } from "./ChatWidgets.jsx";
import ToolActivity, { Counts, ReasoningBlock } from "./ToolActivity.jsx";

const MemoMarkdownBlock = React.memo(MarkdownBlock);

function CompactionDivider({ block }) {
  const line = <span className="h-px flex-1 bg-[var(--border)]" />;
  const sizes = block.before > 0 && block.after > 0 ? ` · ${block.before.toLocaleString()} → ${block.after.toLocaleString()} token` : "";
  return (
    <div
      className="w-full flex items-center gap-2.5 py-1.5 text-[11.5px] text-[var(--text-muted)] select-none"
      title="Model buradan önceki mesajları özet olarak görür. Sohbet geçmişin silinmez."
    >
      {line}
      <Layers className={`w-3 h-3 shrink-0 ${block.pending ? "animate-pulse text-[var(--accent-text)]" : ""}`} />
      <span>{block.pending ? "Bağlam özetleniyor…" : `Buradan öncesi model için özetlendi${sizes}`}</span>
      {line}
    </div>
  );
}

const AssistantMessageBubble = React.memo(function AssistantMessageBubble({ m, idx, ctx }) {
  const { forkFromMessage, liveMetrics, messages, openReviewPanel, regenerateFromAssistant, setPreviewArtifact, slots, streaming, theme, toast } = ctx;
  const bgJobsById = React.useMemo(
    () => new Map((slots?.bg_jobs || []).map((j) => [j.job_id, j])),
    [slots?.bg_jobs]
  );
  const turnChanges = React.useMemo(() => extractSessionFileChanges([m], 0), [m]);
  const turnAdded = React.useMemo(
    () => turnChanges.files.reduce((acc, f) => acc + (Number(f.added) || 0), 0),
    [turnChanges]
  );
  const turnRemoved = React.useMemo(
    () => turnChanges.files.reduce((acc, f) => acc + (Number(f.removed) || 0), 0),
    [turnChanges]
  );
  const entries = React.useMemo(() => groupAssistantBlocks(m.blocks), [m.blocks]);
  const msgKey = m.id || m.ts || m.created_at || idx;
  return (
                  <div
                    key={msgKey}
                    className="flex flex-col gap-2 group min-w-0"
                  >
                    <div className="flex-1 min-w-0 flex flex-col gap-2">
                      {/* Kronolojik bloklar — art arda araçlar tek iş grubunda toplanır */}
                      {entries.map((entry) => {
                        if (entry.kind === "tool_group" || entry.block?.type === "tool") {
                          const items = entry.items || [{ block: entry.block, index: entry.index }];
                          return (
                            <ToolActivity
                              key={`${msgKey}-t-${items[0].index}`}
                              items={items}
                              live={Boolean(m.live) && entry === entries[entries.length - 1]}
                              jobsById={bgJobsById}
                              theme={theme}
                              onOpenFile={openReviewPanel}
                              toast={toast}
                            />
                          );
                        }
                        const b = entry.block;
                        if (!b) return null;
                        const key = `${msgKey}-${b.type}-${entry.index}`;
                        if (b.type === "reasoning") {
                          return <ReasoningBlock key={key} text={b.text} live={Boolean(m.live) && entry.index === m.blocks.length - 1} />;
                        }
                        if (b.type === "compaction") return <CompactionDivider key={key} block={b} />;
                        return (
                          <div key={key} className="w-full min-w-0">
                            <MemoMarkdownBlock content={b.text} theme={theme} onPreview={setPreviewArtifact} />
                          </div>
                        );
                      })}

                      {m.live && (!m.blocks || m.blocks.length === 0) && (
                        <div className="glass-metrics-bar inline-flex items-center gap-2.5 self-start px-3.5 py-2 rounded-2xl">
                          <span className="flex items-center gap-1">
                            <span className="w-1.5 h-1.5 rounded-full bg-[var(--accent)] animate-bounce" />
                            <span className="w-1.5 h-1.5 rounded-full bg-[var(--accent)] animate-bounce [animation-delay:0.14s]" />
                            <span className="w-1.5 h-1.5 rounded-full bg-[var(--accent)] animate-bounce [animation-delay:0.28s]" />
                          </span>
                          <span className="text-[12px] font-medium text-[var(--text-secondary)]">
                            Yanıt hazırlanıyor…
                          </span>
                        </div>
                      )}

                      {/* Canlı metrik satırı — tek kaynak Strata /metrics; okuma ve yazma kesinlikle ayrı */}
                      {m.live && m.meta?.startTs && (() => {
                        const fromStrata = Boolean(liveMetrics.fromStrata);
                        const strataState = fromStrata ? String(liveMetrics.state || "idle") : null;
                        const liveIn = fromStrata
                          ? Number(liveMetrics.promptTokens || 0)
                          : (m.meta?.inputTokens || liveMetrics.promptTokens || liveMetrics.readTarget || 0);
                        const liveOut = fromStrata
                          ? Number(liveMetrics.outputTokens || 0)
                          : ((liveMetrics.decoded || 0) + (liveMetrics.reasonTokens || 0) || m.meta?.outputTokens || 0);
                        const liveCached = fromStrata
                          ? Number(liveMetrics.cached || 0)
                          : (m.meta?.cachedInput || liveMetrics.cached || 0);
                        const liveCachePct = fromStrata
                          ? Number(liveMetrics.cacheHitPct || 0)
                          : liveIn > 0
                            ? Math.min(100, Math.round((liveCached / liveIn) * 100))
                            : 0;
                        const readTarget = Number(liveMetrics.readTarget || 0);
                        const readDone = Math.min(readTarget, Number(liveMetrics.readDone || 0));
                        const readRemaining = fromStrata
                          ? Number(liveMetrics.readRemaining || Math.max(0, readTarget - readDone))
                          : Math.max(0, readTarget - readDone);
                        const readPct = fromStrata
                          ? Number(liveMetrics.readPct || 0)
                          : readTarget > 0
                            ? Math.min(100, Math.round((readDone / readTarget) * 100))
                            : 0;
                        const readEtaSec = fromStrata
                          ? Number(liveMetrics.readEtaSec || 0)
                          : (liveMetrics.readSpeed > 0 && readRemaining > 0
                              ? readRemaining / liveMetrics.readSpeed
                              : 0);

                        const isReadingPhase = fromStrata
                          ? strataState === "reading"
                          : (readTarget > 0 && liveOut === 0);
                        const isWritingPhase = fromStrata
                          ? strataState === "generating"
                          : liveOut > 0;

                        return (
                          <div className="inline-flex flex-wrap items-center self-start gap-x-3 gap-y-1 text-[11px] font-mono tabular text-[var(--text-muted)]">
                            <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
                              <StatusDot state={isReadingPhase ? "info" : "accent"} pulse className="w-1.5 h-1.5" />
                              <LiveElapsed startTs={m.meta?.startTs} />
                            </span>

                            {isReadingPhase && (
                              <>
                                <span className="text-[var(--info-text)] font-medium">Okunuyor</span>
                                {readTarget > 0 ? (
                                  <span title="Okunan / toplam yeni giriş tokenı (Strata prefill)">
                                    ↓{readDone.toLocaleString()} / {readTarget.toLocaleString()}
                                    {readPct > 0 ? ` (${readPct}%)` : ""}
                                  </span>
                                ) : liveIn > 0 ? (
                                  <span title="Toplam giriş tokenı (önbellekten)">
                                    ↓{liveIn.toLocaleString()}
                                  </span>
                                ) : null}
                                {readEtaSec > 0 ? (
                                  <span className="text-[var(--text-secondary)]" title="Okumanın bitmesine kalan tahmini süre">
                                    ~{formatDuration(readEtaSec * 1000) || "<1sn"} kaldı
                                  </span>
                                ) : null}
                                {liveMetrics.readSpeed > 0 ? (
                                  <span className="text-[var(--info-text)]" title="Strata canlı okuma (prefill) hızı">
                                    {liveMetrics.readSpeed.toFixed(1)} t/s okuma
                                  </span>
                                ) : null}
                                {liveCached > 0 && liveCachePct > 0 ? (
                                  <span className="inline-flex items-center gap-0.5 text-[var(--success-text)]" title="KV önbellek oranı (reused / prompt_tokens)">
                                    <Zap className="w-3 h-3" />
                                    {liveCachePct}%
                                  </span>
                                ) : null}
                              </>
                            )}

                            {!isReadingPhase && isWritingPhase && (
                              <>
                                <span className="text-[var(--accent-text)] font-medium">Yazıyor</span>
                                {liveOut > 0 ? (
                                  <span title="Canlı üretilen token (Strata Generated)">
                                    ↑{liveOut.toLocaleString()}
                                  </span>
                                ) : null}
                                {liveMetrics.writeSpeed > 0 ? (
                                  <span className="text-[var(--accent-text)]" title="Strata canlı yazma (decode) hızı">
                                    {liveMetrics.writeSpeed.toFixed(1)} t/s yazma
                                  </span>
                                ) : null}
                              </>
                            )}
                          </div>
                        );
                      })()}

                      {/* Deterministic Task Verification Gate rozeti */}
                      {m.meta?.verification && Number(m.meta.verification.checked) > 0 && (
                        <div
                          data-testid="turn-verification-badge"
                          title={
                            (m.meta.verification.details || [])
                              .map((d) => `${d.ok ? "✓" : "✗"} ${d.path}: ${d.message}`)
                              .join("\n") || undefined
                          }
                          className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-[11.5px] font-medium mt-1 ${
                            m.meta.verification.passed
                              ? "border-[#3fb950]/25 bg-[#3fb950]/[0.08] text-[#3fb950]"
                              : "border-[#f0b44c]/30 bg-[#f0b44c]/[0.1] text-[#f0b44c]"
                          }`}
                        >
                          {m.meta.verification.passed ? (
                            <>
                              <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                              <span>Doğrulandı · {m.meta.verification.checked} dosya</span>
                            </>
                          ) : (
                            <>
                              <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                              <span>
                                Doğrulama uyarısı · {m.meta.verification.failed}/{m.meta.verification.checked} hata
                              </span>
                            </>
                          )}
                        </div>
                      )}

                      {/* Antigravity tarzı tur bazlı değiştirilen dosyalar özeti */}
                      {!m.live && turnChanges.files.length > 0 && (
                        <div
                          data-testid="turn-file-summary-bar"
                          className="w-full rounded-[10px] border border-[var(--border)] bg-[var(--bg-surface)] px-3.5 py-2 flex items-center justify-between gap-2 mt-1"
                        >
                          <button
                            type="button"
                            onClick={() => openReviewPanel?.(turnChanges.files[0]?.path || null)}
                            className="inline-flex items-center gap-2 text-[13px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer min-w-0"
                          >
                            <span className="truncate">
                              {turnChanges.files.length} dosya değiştirildi
                            </span>
                            <Counts added={turnAdded} removed={turnRemoved} className="text-[12.5px]" />
                            <ChevronRight className="w-3.5 h-3.5 opacity-60 shrink-0" />
                          </button>
                          <button
                            type="button"
                            onClick={() => openReviewPanel?.(turnChanges.files[0]?.path || null)}
                            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border border-[var(--border)] bg-[var(--bg-elevated)] hover:bg-[var(--bg-active)] text-[12.5px] font-medium text-[var(--text-primary)] transition cursor-pointer shrink-0"
                          >
                            <FileDiff className="w-3.5 h-3.5 opacity-80" />
                            <span>İncele</span>
                          </button>
                        </div>
                      )}

                      {/* Tamamlanan mesaj alt bilgisi — tek kaynak Strata /metrics requests[0] */}
                      {!m.live && (m.blocks?.length > 0 || m.meta?.durMs || m.meta?.inputTokens || m.meta?.outputTokens) && (
                        <div className="flex flex-wrap items-center justify-between gap-2 pt-2 mt-0.5 border-t border-[var(--border-subtle)]/60">
                          <div className="inline-flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[10.5px] font-mono tabular text-[var(--text-muted)]">
                            {m.meta?.durMs ? (
                              <span title="Toplam süre">{formatDuration(m.meta.durMs) || "<1sn"}</span>
                            ) : null}
                            {m.meta?.inputTokens ? (
                              <span title="Toplam giriş token (Strata Prompt)">↓{m.meta.inputTokens.toLocaleString()}</span>
                            ) : null}
                            {m.meta?.outputTokens ? (
                              <span title="Toplam çıkış token (Strata Output)">↑{m.meta.outputTokens.toLocaleString()}</span>
                            ) : null}
                            {m.meta?.measuredReadSpeed > 0 ? (
                              <span className="text-[var(--info-text)]" title="Strata gerçek okuma (prefill) hızı">
                                {Number(m.meta.measuredReadSpeed).toFixed(1)} t/s okuma
                              </span>
                            ) : null}
                            {(() => {
                              const isStrataMeta = Boolean(m.meta?.readFromStrata || m.meta?.writeFromStrata);
                              const writeSpd =
                                m.meta?.measuredWriteSpeed > 0
                                  ? Number(m.meta.measuredWriteSpeed)
                                  : !isStrataMeta && m.meta?.outputTokens > 0 && m.meta?.writeMs >= 200
                                  ? m.meta.outputTokens / (m.meta.writeMs / 1000)
                                  : 0;
                              return writeSpd > 0 ? (
                                <span className="text-[var(--accent-text)]" title="Strata gerçek yazma (decode) hızı">
                                  {writeSpd.toFixed(1)} t/s yazma
                                </span>
                              ) : null;
                            })()}
                            {m.meta?.cachedInput > 0 && m.meta?.inputTokens > 0 ? (
                              <span className="inline-flex items-center gap-0.5 text-[var(--success-text)]" title="KV önbellek oranı (reused / prompt_tokens)">
                                <Zap className="w-3 h-3" />
                                {Math.min(100, Math.round((m.meta.cachedInput / m.meta.inputTokens) * 100))}%
                              </span>
                            ) : null}
                            {m.meta?.status === "İptal" ? (
                              <span className="text-[var(--danger-text)]">İptal</span>
                            ) : null}
                            {m.meta?.saat ? (
                              <span title="Bitiş saati">{m.meta.saat}</span>
                            ) : null}
                          </div>

                          <div className="inline-flex items-center gap-1 opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition">
                            {forkFromMessage && (
                              <button
                                type="button"
                                disabled={streaming}
                                onClick={() => forkFromMessage(idx)}
                                data-testid="fork-msg-btn"
                                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
                                title="Bu mesajdan yeni sohbet dalı aç (Fork)"
                              >
                                <GitBranch className="w-3 h-3" />
                                Dallandır
                              </button>
                            )}
                            {messages.slice(0, idx).some((x) => x.role === "user") && (
                              <button
                                type="button"
                                disabled={streaming}
                                onClick={() => regenerateFromAssistant(idx)}
                                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
                                title="Bu yanıtı yeniden üret"
                              >
                                <RotateCcw className="w-3 h-3" />
                                Tekrarla
                              </button>
                            )}
                            {extractPlainText(m) && <CopyBtn text={extractPlainText(m)} />}
                          </div>
                        </div>
                      )}
                    </div>
                  </div>
  );
});

export default AssistantMessageBubble;
