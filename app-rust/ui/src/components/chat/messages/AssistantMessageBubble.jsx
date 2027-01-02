import React from "react";
import { AlertTriangle, ChevronRight, FileDiff, GitBranch, Layers, RotateCcw, Zap } from "lucide-react";
import MarkdownBlock from "../../markdown/MarkdownBlock.jsx";
import { Mark } from "../../common/ui.jsx";
import { formatDuration, extractPlainText, groupAssistantBlocks } from "../../../utils/chat/chatHelpers.js";
import { extractSessionFileChanges } from "../../../utils/app/floatingDockLayout.js";
import { LiveElapsed, CopyBtn } from "./ChatWidgets.jsx";
import ToolActivity, { Counts, ReasoningBlock } from "./ToolActivity.jsx";

const MemoMarkdownBlock = React.memo(MarkdownBlock);

function CompactionDivider({ block }) {
  const line = <span className="h-px flex-1 bg-[var(--border)]" />;
  const sizes = block.before > 0 && block.after > 0 ? ` · ${block.before.toLocaleString("tr-TR")} → ${block.after.toLocaleString("tr-TR")} token` : "";
  return (
    <div
      className="w-full flex items-center gap-2.5 py-1.5 text-[12px] text-[var(--text-muted)] select-none"
      title="Model buradan önceki mesajları özet olarak görür. Sohbet geçmişin silinmez."
    >
      {line}
      <Layers className={`w-3 h-3 shrink-0 ${block.pending ? "animate-pulse text-[var(--accent-text)]" : ""}`} />
      <span>{block.pending ? "Context özetleniyor…" : `Buradan öncesi model için özetlendi${sizes}`}</span>
      {line}
    </div>
  );
}

/** Süren yanıtın alt satırı; sayıların tek kaynağı Strata /metrics, okuma ve yazma ayrıdır. */
function LiveLine({ m, liveMetrics, streaming }) {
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
      <div className="inline-flex flex-wrap items-center self-start gap-x-3 gap-y-1 text-[12px] font-mono tabular text-[var(--text-muted)]">
        <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
          <Mark state={isReadingPhase ? "info" : "on"} busy />
          {m.meta?.startTs && <LiveElapsed startTs={m.meta.startTs} />}
        </span>
        {m.meta?.reviewing && streaming && <span className="font-sans text-[var(--text-secondary)]">Denetleniyor</span>}
        {m.meta?.notice && <span className="font-sans text-[var(--text-secondary)]">{m.meta.notice}</span>}
        {!m.meta?.notice && !isReadingPhase && !isWritingPhase && !m.blocks?.length && <span className="font-sans text-[var(--text-secondary)]">Yanıt hazırlanıyor</span>}

        {isReadingPhase && (
          <>
            <span className="text-[var(--info-text)] font-medium">Okunuyor</span>
            {readTarget > 0 ? (
              <span title="Okunan / toplam yeni giriş tokenı (Strata prefill)">
                ↓{readDone.toLocaleString("tr-TR")} / {readTarget.toLocaleString("tr-TR")}
                {readPct > 0 ? ` (${readPct}%)` : ""}
              </span>
            ) : liveIn > 0 ? (
              <span title="Toplam giriş tokenı (önbellekten)">
                ↓{liveIn.toLocaleString("tr-TR")}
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
                ↑{liveOut.toLocaleString("tr-TR")}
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
}

/** `liveMetrics` yalnız süren yanıta verilir; biten yanıtlar her ölçümde yeniden çizilmez. */
const AssistantMessageBubble = React.memo(function AssistantMessageBubble({ m, idx, canRepeat, liveMetrics, jobsById, streaming, theme, forkFromMessage, openReviewPanel, regenerateFromAssistant, setPreviewArtifact, toast }) {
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
                              jobsById={jobsById}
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

                      {m.live && <LiveLine m={m} liveMetrics={liveMetrics} streaming={streaming} />}

                      {/* Yalnız hata bulan denetim yazılır; sorunsuz dosya için bilgi verilmez. */}
                      {Number(m.meta?.verification?.failed) > 0 && (
                        <div
                          data-testid="turn-verification-badge"
                          title={(m.meta.verification.details || []).filter((d) => !d.ok && d.check !== "unchecked").map((d) => `${d.path}: ${d.message}`).join("\n") || undefined}
                          className="inline-flex items-center gap-1.5 self-start px-2.5 py-1 rounded-lg bg-[var(--warning-soft)] text-[13px] text-[var(--warning-text)] mt-1"
                        >
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                          <span>{m.meta.verification.failed} dosyada hata bulundu</span>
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
                          <div className="inline-flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[12px] font-mono tabular text-[var(--text-muted)]">
                            {m.meta?.durMs ? (
                              <span title="Toplam süre">{formatDuration(m.meta.durMs) || "<1sn"}</span>
                            ) : null}
                            {m.meta?.inputTokens ? (
                              <span title="Modelin okuduğu token">↓{m.meta.inputTokens.toLocaleString("tr-TR")}</span>
                            ) : null}
                            {m.meta?.outputTokens ? (
                              <span title="Modelin yazdığı token">↑{m.meta.outputTokens.toLocaleString("tr-TR")}</span>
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

                          <div className="ml-auto inline-flex items-center gap-1 opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition">
                            {forkFromMessage && (
                              <button
                                type="button"
                                disabled={streaming}
                                onClick={() => forkFromMessage(idx)}
                                data-testid="fork-msg-btn"
                                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
                                title="Buradan ayrı bir sohbet aç"
                              >
                                <GitBranch className="w-3 h-3" />
                                Dallandır
                              </button>
                            )}
                            {canRepeat && (
                              <button
                                type="button"
                                disabled={streaming}
                                onClick={() => regenerateFromAssistant(idx)}
                                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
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
