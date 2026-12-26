import React from "react";
import { motion } from "framer-motion";
import { Clock, GitBranch, Layers, RotateCcw, Sparkles, Zap } from "lucide-react";
import MarkdownBlock from "../MarkdownBlock.jsx";
import { MinusLogo, Badge, StatusDot } from "../ui.jsx";
import { AnimatedAccordionCard, EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { summarizeToolArgs, formatDuration, extractPlainText } from "../../utils/chatHelpers.js";
import { LiveElapsed, CopyBtn, AutoScrollPane } from "./ChatWidgets.jsx";

const MemoMarkdownBlock = React.memo(MarkdownBlock);

export default function AssistantMessageBubble({ m, idx, ctx }) {
  const { forkFromMessage, liveMetrics, messages, regenerateFromAssistant, setPreviewArtifact, slots, streaming, theme, toast } = ctx;
  return (
                  <motion.div
                    key={idx}
                    initial={{ opacity: 0, y: 10 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.22, ease: EASE_OUT_EXPO }}
                    className="flex items-start gap-3.5 group min-w-0"
                  >
                    <MinusLogo size={30} active={Boolean(m.live)} className="mt-0.5 rounded-[10px] shrink-0" />
                    <div className="flex-1 min-w-0 flex flex-col gap-2.5">
                      <div className="flex items-center gap-2 leading-none">
                        <span className="glass-heading text-[13.5px] font-bold">
                          Minus
                        </span>
                        {m.live ? (
                          <span className="glass-btn-accent inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full text-[10.5px] font-mono font-medium">
                            <StatusDot state="accent" pulse className="w-1.5 h-1.5" />
                            Üretiyor…
                          </span>
                        ) : m.meta?.saat ? (
                          <span className="text-[10.5px] font-mono text-[var(--text-muted)]">
                            {m.meta.saat}
                          </span>
                        ) : null}
                      </div>
                      {/* Kronolojik bloklar — düşünme, metin, kod ve her araç çağrısı tek tek sırayla */}
                      {(m.blocks || []).map((b, bi) => {
                        const renderToolCard = (b, bi, keyPrefix = "t") => {
                          const liveBgJob = b.bgJobId
                            ? (slots?.bg_jobs || []).find((j) => j.job_id === b.bgJobId)
                            : null;
                          const isBgRunning = Boolean(liveBgJob && liveBgJob.status === "running");
                          const isBgKilled = Boolean(liveBgJob && liveBgJob.status === "killed");
                          const isBgFailed = Boolean(liveBgJob && liveBgJob.status === "failed");
                          const isRunning = !b.done || isBgRunning;
                          const durMsVal =
                            liveBgJob && !isBgRunning && liveBgJob.elapsed_ms > 0
                              ? liveBgJob.elapsed_ms
                              : b.durationMs > 0
                              ? b.durationMs
                              : b.endedAt && b.startedAt
                              ? b.endedAt - b.startedAt
                              : 0;
                          const dur = formatDuration(durMsVal) || (!isRunning && b.done ? "<1ms" : "");
                          const cmdPreview = summarizeToolArgs(b.args);
                          const hasErr = !!b.isError || isBgFailed || isBgKilled;
                          const hasSplitStreams = Boolean(b.stdout || b.stderr);
                          const badgeTone = !b.done
                            ? "warn"
                            : isBgRunning
                            ? "info"
                            : hasErr
                            ? "danger"
                            : "success";
                          const badgeText = !b.done
                            ? "Çalışıyor"
                            : isBgRunning
                            ? "Arka Planda Çalışıyor"
                            : isBgKilled
                            ? "Durduruldu"
                            : hasErr
                            ? b.exitCode !== null && b.exitCode !== undefined
                              ? `Hata · ${b.exitCode}`
                              : "Hata"
                            : "Tamamlandı";
                          return (
                            <AnimatedAccordionCard
                              key={`${keyPrefix}-${b.id || bi}`}
                              defaultOpen={false}
                              forceOpen={!!b.partial}
                              style={
                                isRunning
                                  ? { borderColor: isBgRunning ? "var(--info-border, var(--warning-border))" : "var(--warning-border)" }
                                  : hasErr
                                  ? { borderColor: "var(--danger-border)" }
                                  : undefined
                              }
                              className="glass-tool-card w-full min-w-0 rounded-2xl overflow-hidden"
                              headerClassName="px-3.5 py-2.5 font-mono text-xs flex items-center justify-between gap-2 select-none cursor-pointer hover:bg-white/[0.04] transition"
                              renderHeader={(chevron) => (
                                <>
                                  <span className="flex items-center gap-2 min-w-0 flex-1">
                                    {chevron}
                                    <StatusDot
                                      state={isRunning ? (b.isBackground || isBgRunning ? "info" : "warn") : hasErr ? "err" : "on"}
                                      pulse={isRunning}
                                      className="w-1.5 h-1.5 shrink-0"
                                    />
                                    <span className="text-[var(--text-primary)] font-medium shrink-0">
                                      {b.partial ? `Hazırlanıyor: ${b.name}` : b.name}
                                    </span>
                                    {cmdPreview && (
                                      <span className="truncate text-[11px] text-[var(--text-muted)] font-normal">
                                        {cmdPreview}
                                      </span>
                                    )}
                                    {b.isBackground && (
                                      <Badge tone="info">
                                        <Layers className="w-3 h-3" /> Arka plan
                                      </Badge>
                                    )}
                                    {b.cached && (
                                      <Badge tone="success">Önbellek</Badge>
                                    )}
                                    {b.offloadedPath && (
                                      <button
                                        type="button"
                                        onClick={(e) => {
                                          e.stopPropagation();
                                          navigator.clipboard?.writeText(b.offloadedPath)
                                            ?.then(() => toast?.("Tam çıktı dosya yolu kopyalandı."))
                                            ?.catch(() => {});
                                        }}
                                        title={`Tam çıktı dosyaya aktarıldı (yolu kopyalamak için tıkla): ${b.offloadedPath}`}
                                        className="cursor-pointer"
                                      >
                                        <Badge tone="warn">Dosyaya aktarıldı</Badge>
                                      </button>
                                    )}
                                  </span>
                                  <span className="flex items-center gap-2 shrink-0">
                                    {isRunning ? (
                                      <span className="text-[10.5px] font-mono tabular text-[var(--warning-text)]">
                                        <LiveElapsed startTs={liveBgJob?.started_ms || b.startedAt || Date.now()} />
                                      </span>
                                    ) : dur ? (
                                      <span className="text-[10.5px] font-mono tabular text-[var(--text-muted)]">
                                        {dur}
                                      </span>
                                    ) : null}
                                    <Badge tone={badgeTone}>{badgeText}</Badge>
                                  </span>
                                </>
                              )}
                            >
                              {(b.args || b.stdout || b.stderr || b.result) && (
                                <AutoScrollPane
                                  contentKey={`${b.args?.length || 0}-${b.stdout?.length || 0}-${b.stderr?.length || 0}-${b.result?.length || 0}-${b.done ? 1 : 0}`}
                                  className="border-t border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)] max-h-[38vh] overflow-y-auto"
                                >
                                  {b.args ? (
                                    <div className="p-3">
                                      <div className="flex items-center justify-between gap-2 mb-1.5">
                                        <span className="text-[10px] font-medium uppercase tracking-wider text-[var(--text-muted)]">
                                          Girdi / Komut
                                        </span>
                                        <CopyBtn text={b.args} />
                                      </div>
                                      <pre className="font-mono text-[11.5px] leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap break-words">
                                        {b.args}
                                      </pre>
                                    </div>
                                  ) : null}
                                  {hasSplitStreams ? (
                                    <>
                                      {b.stdout ? (
                                        <div className="p-3">
                                          <div className="flex items-center justify-between gap-2 mb-1.5">
                                            <span className="text-[10px] font-medium uppercase tracking-wider text-[var(--text-muted)]">
                                              Çıktı (stdout)
                                            </span>
                                            <CopyBtn text={b.stdout} />
                                          </div>
                                          <pre className="font-mono text-[11.5px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words">
                                            {b.stdout}
                                          </pre>
                                        </div>
                                      ) : null}
                                      {b.stderr ? (
                                        <div className="p-3 bg-[var(--danger-soft)]">
                                          <div className="flex items-center justify-between gap-2 mb-1.5">
                                            <span className="text-[10px] font-medium uppercase tracking-wider text-[var(--danger-text)]">
                                              Hata (stderr)
                                            </span>
                                            <CopyBtn text={b.stderr} />
                                          </div>
                                          <pre className="font-mono text-[11.5px] leading-relaxed text-[var(--danger-text)] whitespace-pre-wrap break-words">
                                            {b.stderr}
                                          </pre>
                                        </div>
                                      ) : null}
                                    </>
                                  ) : b.result ? (
                                    <div className="p-3">
                                      <div className="flex items-center justify-between gap-2 mb-1.5">
                                        <span className="text-[10px] font-medium uppercase tracking-wider text-[var(--text-muted)]">
                                          {b.result.includes("```diff\n") ? "Kod Farkı (Diff)" : "Çıktı"}
                                        </span>
                                        <CopyBtn text={b.result} />
                                      </div>
                                      {b.result.includes("```diff\n") ? (
                                        (() => {
                                          const idx = b.result.indexOf("```diff\n");
                                          const header = b.result.slice(0, idx).trim();
                                          const rest = b.result.slice(idx + 8);
                                          const endIdx = rest.lastIndexOf("```");
                                          const diffBody = (endIdx >= 0 ? rest.slice(0, endIdx) : rest).replace(/\n$/, "");
                                          return (
                                            <div className="space-y-1.5" data-testid="tool-diff-view">
                                              {header && (
                                                <div className="font-mono text-[11px] text-[var(--text-secondary)]">
                                                  {header}
                                                </div>
                                              )}
                                              <div className="rounded-lg border border-white/10 bg-[#0b1020]/90 p-2 font-mono text-[11.5px] leading-relaxed overflow-x-auto">
                                                {diffBody.split("\n").map((line, di) => {
                                                  const cls =
                                                    line.startsWith("+") && !line.startsWith("+++")
                                                      ? "bg-emerald-500/18 text-emerald-300 px-1.5 rounded"
                                                      : line.startsWith("-") && !line.startsWith("---")
                                                      ? "bg-rose-500/18 text-rose-300 px-1.5 rounded"
                                                      : line.startsWith("@@")
                                                      ? "text-sky-300 px-1.5"
                                                      : "text-slate-400 px-1.5";
                                                  return (
                                                    <div key={di} className={`whitespace-pre ${cls}`}>
                                                      {line || " "}
                                                    </div>
                                                  );
                                                })}
                                              </div>
                                            </div>
                                          );
                                        })()
                                      ) : (
                                        <pre className="font-mono text-[11.5px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words">
                                          {b.result}
                                        </pre>
                                      )}
                                    </div>
                                  ) : null}
                                </AutoScrollPane>
                              )}
                            </AnimatedAccordionCard>
                          );
                        };

                        if (b.type === "reasoning") {
                          const isLastStreaming =
                            m.live && bi === (m.blocks?.length || 0) - 1;
                          const charLen = (b.text || "").length;
                          return (
                            <AnimatedAccordionCard
                              key={`r-${bi}`}
                              defaultOpen={false}
                              forceOpen={isLastStreaming}
                              className="glass-reasoning-card w-full min-w-0 rounded-xl overflow-hidden group/r"
                              headerClassName="px-3 py-1.5 text-[11px] text-[var(--warning-text)] flex items-center justify-between gap-2 select-none cursor-pointer hover:bg-white/[0.04] transition"
                              chevronClassName="text-[var(--warning-text)]"
                              renderHeader={(chevron) => (
                                <>
                                  <span className="flex items-center gap-1.5 min-w-0">
                                    {chevron}
                                    <Sparkles
                                      className={`w-3 h-3 text-[var(--warning-text)] shrink-0 ${
                                        isLastStreaming ? "animate-pulse" : ""
                                      }`}
                                    />
                                    <span className="font-semibold tracking-tight">
                                      {isLastStreaming ? "Düşünüyor…" : "Düşünme süreci"}
                                    </span>
                                    {!isLastStreaming && charLen > 0 && (
                                      <span className="text-[10px] font-mono text-[var(--text-muted)] px-1.5 py-0.2 rounded bg-[var(--bg-canvas)]/40 border border-[var(--border-subtle)]">
                                        {charLen.toLocaleString()} krk
                                      </span>
                                    )}
                                  </span>
                                  <Badge tone="warn" className="shrink-0 text-[10px] py-0">
                                    {isLastStreaming ? "Canlı" : "Tamamlandı"}
                                  </Badge>
                                </>
                              )}
                            >
                              <AutoScrollPane
                                as="pre"
                                contentKey={`${b.text?.length || 0}-${isLastStreaming ? 1 : 0}`}
                                className="px-3 pb-2.5 pt-2 border-t border-[var(--warning-border)]/35 font-mono italic text-[11px] leading-snug text-[var(--text-secondary)]/85 whitespace-pre-wrap break-words max-h-[20vh] overflow-y-auto"
                              >
                                {b.text}
                                {isLastStreaming && (
                                  <span className="inline-block w-1.5 h-3 bg-[var(--warning)] animate-pulse ml-0.5 align-middle rounded-sm" />
                                )}
                              </AutoScrollPane>
                            </AnimatedAccordionCard>
                          );
                        }

                        if (b.type === "tool") {
                          return renderToolCard(b, bi);
                        }

                        const prevIsReasoning = bi > 0 && m.blocks[bi - 1]?.type === "reasoning";
                        const hasReasoningInMsg = (m.blocks || []).some((x) => x.type === "reasoning");
                        const showAnswerLabel =
                          prevIsReasoning || (hasReasoningInMsg && bi > 0 && b.type === "text" && m.blocks[bi - 1]?.type !== "text");

                        return (
                          <div key={`x-${bi}`} className="w-full min-w-0">
                            {showAnswerLabel && (
                              <div className="inline-flex items-center gap-1.5 mb-2 px-2 py-0.5 rounded-full bg-[var(--accent-soft)] border border-[var(--accent-border)] text-[10px] font-semibold uppercase tracking-wider text-[var(--accent-text)]">
                                <span className="w-1.5 h-1.5 rounded-full bg-[var(--accent)]" />
                                Yanıt
                              </div>
                            )}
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

                      {/* Canlı metrik satırı — model yazmaya başladığı andan itibaren görünür */}
                      {m.live && m.meta?.startTs && (() => {
                        const liveIn = m.meta?.inputTokens || liveMetrics.readTarget || 0;
                        const liveOut =
                          (liveMetrics.decoded || 0) + (liveMetrics.reasonTokens || 0) ||
                          m.meta?.outputTokens ||
                          0;
                        const liveCached = m.meta?.cachedInput || liveMetrics.cached || 0;
                        return (
                          <div className="inline-flex flex-wrap items-center self-start gap-x-3 gap-y-1 text-[11px] font-mono tabular text-[var(--text-muted)]">
                            <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
                              <StatusDot state="accent" pulse className="w-1.5 h-1.5" />
                              <LiveElapsed startTs={m.meta.startTs} />
                            </span>
                            {liveIn > 0 ? (
                              <span title="Giriş token">↓{liveIn.toLocaleString()}</span>
                            ) : null}
                            {liveOut > 0 ? (
                              <span title="Canlı üretilen token">↑{liveOut.toLocaleString()}</span>
                            ) : null}
                            {liveMetrics.readSpeed > 0 ? (
                              <span className="text-[var(--info-text)]" title="Canlı okuma hızı">
                                {liveMetrics.readSpeed.toFixed(1)} t/s okuma
                              </span>
                            ) : null}
                            {liveMetrics.writeSpeed > 0 ? (
                              <span className="text-[var(--accent-text)]" title="Canlı yazma hızı">
                                {liveMetrics.writeSpeed.toFixed(1)} t/s yazma
                              </span>
                            ) : null}
                            {liveCached > 0 && (m.meta?.inputTokens || liveIn + liveCached) > 0 ? (
                              <span className="inline-flex items-center gap-0.5 text-[var(--success-text)]" title="Cache oranı">
                                <Zap className="w-3 h-3" />
                                {Math.min(100, (liveCached / (m.meta?.inputTokens || liveIn + liveCached)) * 100).toFixed(0)}%
                              </span>
                            ) : null}
                          </div>
                        );
                      })()}

                      {/* Tamamlanan mesaj alt bilgisi + gerçek okuma/yazma hızları */}
                      {!m.live && (m.blocks?.length > 0 || m.meta?.durMs || m.meta?.inputTokens || m.meta?.outputTokens || m.meta?.saat) && (
                        <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                          <div className="inline-flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[10.5px] font-mono tabular text-[var(--text-muted)]">
                            {m.meta?.inputTokens ? (
                              <span title="Giriş token">↓{m.meta.inputTokens.toLocaleString()}</span>
                            ) : null}
                            {m.meta?.outputTokens ? (
                              <span title="Çıkış token">↑{m.meta.outputTokens.toLocaleString()}</span>
                            ) : null}
                            {m.meta?.durMs ? (
                              <span title="Toplam süre">{(m.meta.durMs / 1000).toFixed(1)}sn</span>
                            ) : null}
                            {(() => {
                              const newReadTok = Math.max(
                                (m.meta?.inputTokens || 0) - (m.meta?.cachedInput || 0),
                                0
                              );
                              const readSpd =
                                m.meta?.measuredReadSpeed > 0
                                  ? m.meta.measuredReadSpeed
                                  : newReadTok > 0 && m.meta?.readMs > 0
                                  ? newReadTok / (m.meta.readMs / 1000)
                                  : 0;
                              return readSpd > 0 ? (
                                <span className="text-[var(--info-text)]" title="Gerçek okuma hızı">
                                  {readSpd.toFixed(1)} t/s okuma
                                </span>
                              ) : null;
                            })()}
                            {(() => {
                              const writeSpd =
                                m.meta?.measuredWriteSpeed > 0
                                  ? m.meta.measuredWriteSpeed
                                  : m.meta?.outputTokens > 0 && m.meta?.writeMs > 0
                                  ? m.meta.outputTokens / (m.meta.writeMs / 1000)
                                  : 0;
                              return writeSpd > 0 ? (
                                <span className="text-[var(--accent-text)]" title="Gerçek yazma hızı">
                                  {writeSpd.toFixed(1)} t/s yazma
                                </span>
                              ) : null;
                            })()}
                            {m.meta?.cachedInput ? (
                              <span className="inline-flex items-center gap-0.5 text-[var(--success-text)]" title="Cache oranı">
                                <Zap className="w-3 h-3" />
                                {Math.min(100, (m.meta.cachedInput / (m.meta.inputTokens || 1)) * 100).toFixed(0)}%
                              </span>
                            ) : null}
                            {m.meta?.saat ? (
                              <span className="inline-flex items-center gap-1" title="Bitiş saati">
                                <Clock className="w-3 h-3" />
                                {m.meta.saat}
                              </span>
                            ) : null}
                            {m.meta?.status === "İptal" ? (
                              <span className="text-[var(--danger-text)]">İptal</span>
                            ) : null}
                          </div>

                          <div className="inline-flex items-center gap-1 opacity-0 group-hover:opacity-100 transition">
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
                  </motion.div>
  );
}
