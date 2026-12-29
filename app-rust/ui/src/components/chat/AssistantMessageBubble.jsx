import React from "react";
import { motion } from "framer-motion";
import { GitBranch, Layers, RotateCcw, Sparkles, Zap } from "lucide-react";
import { Highlight } from "prism-react-renderer";
import MarkdownBlock from "../MarkdownBlock.jsx";
import { MinusLogo, Badge, StatusDot } from "../ui.jsx";
import { AnimatedAccordionCard, EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { summarizeToolArgs, formatDuration, extractPlainText, parsePartialJsonFields } from "../../utils/chatHelpers.js";
import { detectPrismLang, getVsCodeChrome, classifyTerminalLine, detectGenericOutputKind, parseSearchLine, parseDirListLine } from "../../utils/codeTheme.js";
import { LiveElapsed, CopyBtn, AutoScrollPane } from "./ChatWidgets.jsx";

const MemoMarkdownBlock = React.memo(MarkdownBlock);

export default function AssistantMessageBubble({ m, idx, ctx }) {
  const { forkFromMessage, liveMetrics, messages, regenerateFromAssistant, setPreviewArtifact, slots, streaming, theme, toast } = ctx;
  const [expandedTools, setExpandedTools] = React.useState({});
  const toggleToolExpand = (key) => setExpandedTools((prev) => ({ ...prev, [key]: !prev[key] }));
  const vs = getVsCodeChrome(theme);
  const isLightTheme = vs.isLight;
  const prismTheme = vs.prismTheme;
  const vsBoxCls = vs.boxCls;
  const vsHeaderCls = vs.headerCls;
  const vsGutterCls = vs.gutterCls;
  const vsRowHoverCls = vs.rowHoverCls;
  return (
                  <motion.div
                    key={idx}
                    initial={{ opacity: 0, y: 10 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.22, ease: EASE_OUT_EXPO }}
                    className="flex items-start gap-3 group min-w-0"
                  >
                    <MinusLogo size={30} active={Boolean(m.live)} className="mt-0.5 rounded-[10px] shrink-0" />
                    <div className="flex-1 min-w-0 flex flex-col gap-2.5">
                      <div className="flex items-center gap-2 h-4 leading-none">
                        <span className="glass-heading text-[13px] font-semibold tracking-[-0.01em]">
                          Minus
                        </span>
                        {m.live ? (
                          <span className="glass-btn-accent inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full text-[10.5px] font-mono font-medium">
                            <StatusDot state="accent" pulse className="w-1.5 h-1.5" />
                            Üretiyor…
                          </span>
                        ) : m.meta?.saat ? (
                          <span className="text-[10.5px] font-mono tabular text-[var(--text-muted)]">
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
                          const dur =
                            durMsVal > 0 && durMsVal < 1000
                              ? `${Math.round(durMsVal)}ms`
                              : formatDuration(durMsVal);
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
                            ? "Arka Planda"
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
                              forceOpen={Boolean(b.partial) || (!b.done && (Boolean(b.stdout) || Boolean(b.stderr) || Boolean(b.result)))}
                              style={
                                isRunning
                                  ? { borderColor: isBgRunning ? "var(--info-border, var(--warning-border))" : "var(--warning-border)" }
                                  : hasErr
                                  ? { borderColor: "var(--danger-border)" }
                                  : undefined
                              }
                              className="glass-tool-card w-full min-w-0 rounded-2xl overflow-hidden"
                              headerClassName="px-3.5 py-2.5 font-mono text-xs flex items-center justify-between gap-2 select-none cursor-pointer hover:bg-[var(--bg-hover)] transition"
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
                                        <Layers className="w-3 h-3" /> Arka Plan
                                      </Badge>
                                    )}
                                    {b.cached && (
                                      <Badge tone="success">Önbellek</Badge>
                                    )}
                                    {b.offloadedPath && (
                                      <span
                                        role="button"
                                        tabIndex={0}
                                        onClick={(e) => {
                                          e.stopPropagation();
                                          navigator.clipboard?.writeText(b.offloadedPath)
                                            ?.then(() => toast?.("Tam çıktı dosya yolu kopyalandı."))
                                            ?.catch(() => {});
                                        }}
                                        onKeyDown={(e) => {
                                          if (e.key === "Enter" || e.key === " ") {
                                            e.preventDefault();
                                            e.stopPropagation();
                                            navigator.clipboard?.writeText(b.offloadedPath)
                                              ?.then(() => toast?.("Tam çıktı dosya yolu kopyalandı."))
                                              ?.catch(() => {});
                                          }
                                        }}
                                        title={`Tam çıktı dosyaya aktarıldı (yolu kopyalamak için tıkla): ${b.offloadedPath}`}
                                        className="cursor-pointer inline-flex"
                                      >
                                        <Badge tone="warn">Dosyada</Badge>
                                      </span>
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
                                  className="border-t border-[var(--border-subtle)] max-h-[40vh] overflow-y-auto"
                                >
                                  {(() => {
                                    const tName = b.name || "";
                                    const isWrite = tName === "dosya_yaz" || tName === "write_file";
                                    const isEdit = tName === "dosya_duzenle" || tName === "edit_file";
                                    const isRead = tName === "dosya_oku" || tName === "read_file";
                                    const isShell = ["powershell", "shell", "run_background_job", "view_background_job", "stop_background_job"].includes(tName);
                                    let parsedArgs = null;
                                    if (b.args) {
                                      try {
                                        parsedArgs = typeof b.args === "string" ? JSON.parse(b.args) : b.args;
                                      } catch {}
                                    }
                                    const partialArgs = parsedArgs || (b.args ? parsePartialJsonFields(b.args) : null);

                                    // 1) dosya_duzenle (Tamamlanmış diff kartı VEYA canlı yazılırken akan diff önizlemesi)
                                    if (isEdit && b.result && b.result.includes("```diff\n")) {
                                      const idx = b.result.indexOf("```diff\n");
                                      const rest = b.result.slice(idx + 8);
                                      const endIdx = rest.lastIndexOf("```");
                                      const diffBody = (endIdx >= 0 ? rest.slice(0, endIdx) : rest).replace(/\n$/, "");
                                      const rawLines = diffBody.split("\n");
                                      let fileLabel = "";
                                      let rangeLabel = "";
                                      let addCnt = 0;
                                      let delCnt = 0;
                                      let oldLn = 1;
                                      let newLn = 1;
                                      const diffRows = [];
                                      rawLines.forEach((line) => {
                                        if (line.startsWith("--- ") || line.startsWith("+++ ")) {
                                          if (!fileLabel) {
                                            const full = line.slice(4).trim();
                                            fileLabel = full.split(/[\\/]/).pop() || full;
                                          }
                                          return;
                                        }
                                        const hunk = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@\s*(.*)$/);
                                        if (hunk) {
                                          oldLn = Number(hunk[1]);
                                          newLn = Number(hunk[2]);
                                          if (hunk[3]) rangeLabel = hunk[3].trim();
                                          return;
                                        }
                                        if (line.startsWith("+")) {
                                          addCnt++;
                                          diffRows.push({ kind: "add", num: newLn++, text: line.slice(1).replace(/^ /, "") });
                                        } else if (line.startsWith("-")) {
                                          delCnt++;
                                          diffRows.push({ kind: "del", num: oldLn++, text: line.slice(1).replace(/^ /, "") });
                                        } else {
                                          const num = newLn++;
                                          oldLn++;
                                          diffRows.push({ kind: "ctx", num, text: line });
                                        }
                                      });
                                      const diffLang = detectPrismLang(parsedArgs?.path || parsedArgs?.dosya || fileLabel);
                                      const diffCode = diffRows.map((r) => r.text).join("\n");
                                      return (
                                        <div className="p-2.5" data-testid="tool-diff-view">
                                          <div className={vsBoxCls}>
                                            <div className={vsHeaderCls}>
                                              <div className="flex items-center gap-2 min-w-0">
                                                {rangeLabel && (
                                                  <span className="px-1.5 py-0.5 rounded bg-sky-500/15 text-sky-400 text-[10px] shrink-0">
                                                    {rangeLabel}
                                                  </span>
                                                )}
                                                <span className="inline-flex items-center gap-1.5 text-[10.5px] shrink-0">
                                                  <span className="text-emerald-400">+{addCnt}</span>
                                                  <span className="text-rose-400">-{delCnt}</span>
                                                  <span className={isLightTheme ? "text-[#6e6e6e]" : "text-[#858585]"}>· {diffRows.length} satır</span>
                                                </span>
                                              </div>
                                              <CopyBtn text={diffBody} />
                                            </div>
                                            <Highlight theme={prismTheme} code={diffCode} language={diffLang}>
                                              {({ tokens, getTokenProps }) => (
                                                <div className="py-1.5 font-mono text-[11.5px] leading-[1.6] overflow-x-auto">
                                                  {diffRows.map((row, di) => {
                                                    const rowTokens = tokens[di] || [];
                                                    const rowBg =
                                                      row.kind === "add"
                                                        ? (isLightTheme ? "bg-emerald-500/[0.12] border-l-2 border-emerald-500" : "bg-emerald-500/[0.13] border-l-2 border-emerald-400")
                                                        : row.kind === "del"
                                                          ? (isLightTheme ? "bg-rose-500/[0.12] border-l-2 border-rose-500" : "bg-rose-500/[0.13] border-l-2 border-rose-400")
                                                          : "border-l-2 border-transparent";
                                                    const sign =
                                                      row.kind === "add"
                                                        ? <span className="w-4 select-none text-emerald-400 font-bold shrink-0">+</span>
                                                        : row.kind === "del"
                                                          ? <span className="w-4 select-none text-rose-400 font-bold shrink-0">-</span>
                                                          : <span className="w-4 select-none shrink-0"> </span>;
                                                    return (
                                                      <div key={di} className={`flex px-2 ${rowBg}`}>
                                                        <span className={vsGutterCls}>{row.num}</span>
                                                        {sign}
                                                        <span className="whitespace-pre">
                                                          {rowTokens.length > 0
                                                            ? rowTokens.map((tok, ti) => <span key={ti} {...getTokenProps({ token: tok })} />)
                                                            : (row.text || " ")}
                                                        </span>
                                                      </div>
                                                    );
                                                  })}
                                                </div>
                                              )}
                                            </Highlight>
                                          </div>
                                        </div>
                                      );
                                    }

                                    // 1b) dosya_duzenle canlı akış (argümanlar henüz yazılırken old_text / new_text canlı akışı)
                                    if (isEdit && partialArgs) {
                                      const liveOld = partialArgs.old_text ?? partialArgs.eski_metin;
                                      const liveNew = partialArgs.new_text ?? partialArgs.yeni_metin;
                                      if (typeof liveOld === "string" || typeof liveNew === "string") {
                                        const oldLines = typeof liveOld === "string" ? liveOld.replace(/\r\n/g, "\n").split("\n") : [];
                                        const newLines = typeof liveNew === "string" ? liveNew.replace(/\r\n/g, "\n").split("\n") : [];
                                        const isLiveEdit = Boolean(b.partial || !b.done);
                                        const liveLang = detectPrismLang(partialArgs.path || partialArgs.dosya);
                                        const visibleOld = oldLines.slice(-80);
                                        const visibleNew = newLines.slice(-80);
                                        const liveRows = [
                                          ...visibleOld.map((text, i) => ({ kind: "del", num: oldLines.length - visibleOld.length + i + 1, text })),
                                          ...visibleNew.map((text, i) => ({ kind: "add", num: newLines.length - visibleNew.length + i + 1, text })),
                                        ];
                                        const liveCode = liveRows.map((r) => r.text).join("\n");
                                        return (
                                          <div className="p-2.5" data-testid="tool-diff-live-view">
                                            <div className={vsBoxCls}>
                                              <div className={vsHeaderCls}>
                                                <div className="flex items-center gap-2 min-w-0">
                                                  {isLiveEdit && (
                                                    <span className="px-1.5 py-0.5 rounded bg-amber-500/15 text-amber-400 text-[10px] animate-pulse shrink-0">
                                                      Düzenleniyor…
                                                    </span>
                                                  )}
                                                  <span className="inline-flex items-center gap-1.5 text-[10.5px] shrink-0">
                                                    {newLines.length > 0 && <span className="text-emerald-400">+{newLines.length}</span>}
                                                    {oldLines.length > 0 && <span className="text-rose-400">-{oldLines.length}</span>}
                                                    <span className={isLightTheme ? "text-[#6e6e6e]" : "text-[#858585]"}>· {oldLines.length + newLines.length} satır</span>
                                                  </span>
                                                </div>
                                              </div>
                                              <Highlight theme={prismTheme} code={liveCode} language={liveLang}>
                                                {({ tokens, getTokenProps }) => (
                                                  <div className="py-1.5 font-mono text-[11.5px] leading-[1.6] overflow-x-auto">
                                                    {liveRows.map((row, di) => {
                                                      const rowTokens = tokens[di] || [];
                                                      const isAdd = row.kind === "add";
                                                      const isLastNew = isLiveEdit && isAdd && di === liveRows.length - 1;
                                                      return (
                                                        <div
                                                          key={`${row.kind}-${di}`}
                                                          className={`flex px-2 border-l-2 ${isAdd ? "bg-emerald-500/[0.13] border-emerald-400" : "bg-rose-500/[0.13] border-rose-400"}`}
                                                        >
                                                          <span className={vsGutterCls}>{row.num}</span>
                                                          <span className={`w-4 select-none font-bold shrink-0 ${isAdd ? "text-emerald-400" : "text-rose-400"}`}>
                                                            {isAdd ? "+" : "-"}
                                                          </span>
                                                          <span className="whitespace-pre">
                                                            {rowTokens.length > 0
                                                              ? rowTokens.map((tok, ti) => <span key={ti} {...getTokenProps({ token: tok })} />)
                                                              : (row.text || " ")}
                                                            {isLastNew && (
                                                              <span className="inline-block w-1.5 h-3.5 bg-emerald-400 animate-pulse ml-0.5 align-middle rounded-sm" />
                                                            )}
                                                          </span>
                                                        </div>
                                                      );
                                                    })}
                                                  </div>
                                                )}
                                              </Highlight>
                                            </div>
                                          </div>
                                        );
                                      }
                                    }

                                    // 2) dosya_yaz (VS Code tarzı canlı akan satır numaralı renkli kod kartı)
                                    const writeContent =
                                      parsedArgs?.content ??
                                      parsedArgs?.icerik ??
                                      partialArgs?.content ??
                                      partialArgs?.icerik;
                                    if (isWrite && typeof writeContent === "string") {
                                      const isLiveWrite = Boolean(b.partial || !b.done);
                                      const normalized = writeContent.replace(/\r\n/g, "\n");
                                      const codeLines = (isLiveWrite ? normalized : normalized.replace(/\n$/, "")).split("\n");
                                      const totalLines = codeLines.length;
                                      const writeExpandKey = `w-${b.id || bi}`;
                                      const isWriteExpanded = Boolean(expandedTools[writeExpandKey]);
                                      const maxVisible = isLiveWrite ? 140 : (isWriteExpanded ? totalLines : 120);
                                      const startOffset = isLiveWrite && totalLines > maxVisible ? totalLines - maxVisible : 0;
                                      const visibleLines = isLiveWrite
                                        ? codeLines.slice(startOffset)
                                        : codeLines.slice(0, maxVisible);
                                      const writePath = parsedArgs?.path || parsedArgs?.dosya || partialArgs?.path || partialArgs?.dosya || "";
                                      const writeLang = detectPrismLang(writePath);
                                      const visibleCode = visibleLines.join("\n");
                                      return (
                                        <div className="p-2.5" data-testid="tool-write-view">
                                          <div className={vsBoxCls}>
                                            <div className={vsHeaderCls}>
                                              <div className="flex items-center gap-2 min-w-0">
                                                {isLiveWrite ? (
                                                  <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-400 text-[10px] animate-pulse shrink-0">
                                                    Yazılıyor… · {totalLines} satır
                                                  </span>
                                                ) : (
                                                  <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-400 text-[10px] shrink-0">
                                                    +{totalLines} satır
                                                  </span>
                                                )}
                                                {writeLang !== "clike" && (
                                                  <span className={`text-[10px] uppercase tracking-wider ${isLightTheme ? "text-[#6e6e6e]" : "text-[#858585]"}`}>
                                                    {writeLang}
                                                  </span>
                                                )}
                                              </div>
                                              {!isLiveWrite && <CopyBtn text={writeContent} />}
                                            </div>
                                            <Highlight theme={prismTheme} code={visibleCode} language={writeLang}>
                                              {({ tokens, getTokenProps }) => (
                                                <div className={`py-1.5 font-mono text-[11.5px] leading-[1.6] overflow-x-auto ${isLiveWrite ? "" : (isWriteExpanded ? "max-h-[520px] overflow-y-auto" : "max-h-[280px] overflow-y-auto")}`}>
                                                  {startOffset > 0 && (
                                                    <div className={`px-3 pb-1 text-[10.5px] italic ${isLightTheme ? "text-[#6e6e6e]" : "text-[#858585]"}`}>
                                                      … önceki {startOffset} satır yazıldı
                                                    </div>
                                                  )}
                                                  {tokens.map((lineTokens, li) => (
                                                    <div key={startOffset + li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                      <span className={vsGutterCls}>
                                                        {startOffset + li + 1}
                                                      </span>
                                                      <span className="whitespace-pre">
                                                        {lineTokens.map((tok, ti) => (
                                                          <span key={ti} {...getTokenProps({ token: tok })} />
                                                        ))}
                                                        {isLiveWrite && li === tokens.length - 1 && (
                                                          <span className="inline-block w-1.5 h-3.5 bg-emerald-400 animate-pulse ml-0.5 align-middle rounded-sm" />
                                                        )}
                                                      </span>
                                                    </div>
                                                  ))}
                                                  {!isLiveWrite && totalLines > 120 && (
                                                    <div className={`px-3 pt-1.5 pb-0.5 flex items-center justify-between gap-2 text-[10.5px] border-t ${isLightTheme ? "border-[#e5e5e5] text-[#6e6e6e]" : "border-[#2d2d2d] text-[#858585]"}`}>
                                                      <span>
                                                        {isWriteExpanded
                                                          ? `Tüm satırlar gösteriliyor (${totalLines} satır)`
                                                          : `… +${totalLines - 120} satır daha (toplam ${totalLines} satır)`}
                                                      </span>
                                                      <button
                                                        type="button"
                                                        onClick={() => toggleToolExpand(writeExpandKey)}
                                                        className="px-2 py-0.5 rounded bg-sky-500/15 text-sky-400 hover:bg-sky-500/25 transition cursor-pointer shrink-0"
                                                      >
                                                        {isWriteExpanded ? "Daralt" : `Tümünü göster (${totalLines} satır)`}
                                                      </button>
                                                    </div>
                                                  )}
                                                </div>
                                              )}
                                            </Highlight>
                                          </div>
                                        </div>
                                      );
                                    }

                                    // 3) dosya_oku (VS Code tarzı satır numaralı renkli okuma kartı)
                                    if (isRead && b.result) {
                                      const fp = parsedArgs?.path || parsedArgs?.dosya || "dosya";
                                      const readLang = detectPrismLang(fp);
                                      const rawLines = String(b.result).replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n");
                                      let rangeTag = "";
                                      let bodyLines = rawLines;
                                      if (rawLines[0]?.startsWith("[Satır ")) {
                                        rangeTag = rawLines[0].replace(/^\[|\]$/g, "");
                                        bodyLines = rawLines.slice(1);
                                      }
                                      const readExpandKey = `r-${b.id || bi}`;
                                      const isReadExpanded = Boolean(expandedTools[readExpandKey]);
                                      const startBase = Number(parsedArgs?.start_line || 1);
                                      const sliced = (isReadExpanded ? bodyLines : bodyLines.slice(0, 120)).map((ln, li) => {
                                        const mLine = ln.match(/^(\d+):\s?(.*)$/);
                                        return {
                                          num: mLine ? mLine[1] : startBase + li,
                                          txt: mLine ? mLine[2] : ln,
                                        };
                                      });
                                      const readCode = sliced.map((r) => r.txt).join("\n");
                                      return (
                                        <div className="p-2.5" data-testid="tool-read-view">
                                          <div className={vsBoxCls}>
                                            <div className={vsHeaderCls}>
                                              <div className="flex items-center gap-2 min-w-0">
                                                <span className="px-1.5 py-0.5 rounded bg-sky-500/15 text-sky-400 text-[10px] shrink-0">
                                                  {rangeTag || `${bodyLines.length} satır`}
                                                </span>
                                                {rangeTag && (
                                                  <span className={`text-[10.5px] ${isLightTheme ? "text-[#6e6e6e]" : "text-[#858585]"}`}>
                                                    · {bodyLines.length} satır
                                                  </span>
                                                )}
                                                {readLang !== "clike" && (
                                                  <span className={`text-[10px] uppercase tracking-wider ${isLightTheme ? "text-[#6e6e6e]" : "text-[#858585]"}`}>
                                                    {readLang}
                                                  </span>
                                                )}
                                              </div>
                                              <CopyBtn text={b.result} />
                                            </div>
                                            <Highlight theme={prismTheme} code={readCode} language={readLang}>
                                              {({ tokens, getTokenProps }) => (
                                                <div className={`py-1.5 font-mono text-[11.5px] leading-[1.6] overflow-x-auto overflow-y-auto ${isReadExpanded ? "max-h-[520px]" : "max-h-[280px]"}`}>
                                                  {sliced.map((row, li) => {
                                                    const lineTokens = tokens[li] || [];
                                                    return (
                                                      <div key={li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                        <span className={vsGutterCls}>{row.num}</span>
                                                        <span className="whitespace-pre">
                                                          {lineTokens.length > 0
                                                            ? lineTokens.map((tok, ti) => <span key={ti} {...getTokenProps({ token: tok })} />)
                                                            : (row.txt || " ")}
                                                        </span>
                                                      </div>
                                                    );
                                                  })}
                                                  {bodyLines.length > 120 && (
                                                    <div className={`px-3 pt-1.5 pb-0.5 flex items-center justify-between gap-2 text-[10.5px] border-t ${isLightTheme ? "border-[#e5e5e5] text-[#6e6e6e]" : "border-[#2d2d2d] text-[#858585]"}`}>
                                                      <span>
                                                        {isReadExpanded
                                                          ? `Tüm satırlar gösteriliyor (${bodyLines.length} satır)`
                                                          : `… +${bodyLines.length - 120} satır daha (toplam ${bodyLines.length} satır)`}
                                                      </span>
                                                      <button
                                                        type="button"
                                                        onClick={() => toggleToolExpand(readExpandKey)}
                                                        className="px-2 py-0.5 rounded bg-sky-500/15 text-sky-400 hover:bg-sky-500/25 transition cursor-pointer shrink-0"
                                                      >
                                                        {isReadExpanded ? "Daralt" : `Tümünü göster (${bodyLines.length} satır)`}
                                                      </button>
                                                    </div>
                                                  )}
                                                </div>
                                              )}
                                            </Highlight>
                                          </div>
                                        </div>
                                      );
                                    }

                                    // 4) Terminal / PowerShell / Arka Plan İşleri (VS Code Terminal tarzı renkli + satır numaralı + canlı akış)
                                    if (isShell) {
                                      const cmdLine = String(
                                        parsedArgs?.command ||
                                        parsedArgs?.cmd ||
                                        parsedArgs?.job_id ||
                                        partialArgs?.command ||
                                        partialArgs?.cmd ||
                                        partialArgs?.job_id ||
                                        (b.partial ? "" : b.args) ||
                                        ""
                                      ).trim();
                                      const outText = hasSplitStreams ? (b.stdout || "") : (b.result || "");
                                      const errText = hasSplitStreams ? (b.stderr || "") : "";
                                      const isLiveShell = Boolean(b.partial || !b.done);
                                      const outLines = outText ? outText.replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n") : [];
                                      const errLines = errText ? errText.replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n") : [];
                                      const totalShellLines = outLines.length + errLines.length;
                                      const shellLang = tName === "powershell" ? "powershell" : "bash";
                                      const showInnerCmd = Boolean(cmdLine && (b.partial || cmdLine.length > 72 || cmdLine.includes("\n") || (!outText && !errText)));
                                      const cmdExpandKey = `scmd-${b.id || bi}`;
                                      const isCmdExpanded = Boolean(expandedTools[cmdExpandKey]);
                                      const isLongCmd = cmdLine.length > 140 || cmdLine.includes("\n");
                                      return (
                                        <div className="p-2" data-testid="tool-shell-view">
                                          <div className={`${vsBoxCls} font-mono text-[12.5px]`}>
                                            <div className={vsHeaderCls}>
                                              <div className="flex items-center gap-2 min-w-0 flex-1">
                                                <span className="text-[#4ec9b0] font-bold select-none shrink-0">$</span>
                                                <span className={`text-[11px] uppercase tracking-wider shrink-0 ${vs.mutedCls}`}>
                                                  {tName === "powershell" ? "PowerShell" : "Terminal"}
                                                </span>
                                                {totalShellLines > 0 && (
                                                  <span className={`text-[11px] shrink-0 ${vs.mutedCls}`}>
                                                    · {outLines.length} satır{errLines.length > 0 ? ` · ${errLines.length} hata` : ""}
                                                  </span>
                                                )}
                                              </div>
                                              <CopyBtn text={outText || errText || cmdLine} />
                                            </div>
                                            {showInnerCmd && (
                                              <div
                                                className={`px-3 py-1.5 border-b text-[12px] leading-[1.45] ${
                                                  isLightTheme
                                                    ? "border-[#e5e5e5] bg-[#f8f8f8]/80"
                                                    : "border-[#2d2d2d] bg-[#1b1b1c]"
                                                }`}
                                              >
                                                <div className={isLongCmd && !isCmdExpanded ? "line-clamp-2 break-words" : "whitespace-pre-wrap break-words"}>
                                                  <Highlight theme={prismTheme} code={cmdLine} language={shellLang}>
                                                    {({ tokens, getTokenProps }) => (
                                                      <span>
                                                        {tokens.map((lineToks, li) => (
                                                          <React.Fragment key={li}>
                                                            {li > 0 && "\n"}
                                                            {lineToks.map((tok, ti) => (
                                                              <span key={ti} {...getTokenProps({ token: tok })} />
                                                            ))}
                                                          </React.Fragment>
                                                        ))}
                                                      </span>
                                                    )}
                                                  </Highlight>
                                                </div>
                                                {isLongCmd && (
                                                  <button
                                                    type="button"
                                                    onClick={() => toggleToolExpand(cmdExpandKey)}
                                                    className={`mt-1 text-[11px] hover:underline cursor-pointer ${vs.mutedCls}`}
                                                  >
                                                    {isCmdExpanded ? "Komutu daralt" : "Komutun tamamını gör"}
                                                  </button>
                                                )}
                                              </div>
                                            )}
                                            {outLines.length > 0 && (() => {
                                              const shellExpandKey = `s-${b.id || bi}`;
                                              const isShellExpanded = Boolean(expandedTools[shellExpandKey]);
                                              const shellLimit = 200;
                                              const shellOffset = isLiveShell && outLines.length > shellLimit ? outLines.length - shellLimit : 0;
                                              const visibleShellOut = isLiveShell
                                                ? outLines.slice(shellOffset)
                                                : (isShellExpanded ? outLines : outLines.slice(0, shellLimit));
                                              return (
                                                <div className={`py-1.5 leading-[1.55] overflow-x-auto ${isLiveShell ? "" : (isShellExpanded ? "max-h-[520px] overflow-y-auto" : "max-h-[280px] overflow-y-auto")}`}>
                                                  {shellOffset > 0 && (
                                                    <div className={`px-3 pb-1 text-[11px] italic ${vs.mutedCls}`}>
                                                      … önceki {shellOffset} satır aktı (son {visibleShellOut.length} satır gösteriliyor)
                                                    </div>
                                                  )}
                                                  {visibleShellOut.map((ln, li) => (
                                                    <div key={shellOffset + li} className={`flex px-2.5 ${vsRowHoverCls}`}>
                                                      <span className={vsGutterCls}>{shellOffset + li + 1}</span>
                                                      <span className={`min-w-0 flex-1 whitespace-pre-wrap break-words ${classifyTerminalLine(ln, isLightTheme)}`}>
                                                        {ln || " "}
                                                        {isLiveShell && !errLines.length && li === visibleShellOut.length - 1 && (
                                                          <span className="inline-block w-1.5 h-3.5 bg-amber-400 animate-pulse ml-0.5 align-middle rounded-sm" />
                                                        )}
                                                      </span>
                                                    </div>
                                                  ))}
                                                  {!isLiveShell && outLines.length > shellLimit && (
                                                    <div className={`px-3 pt-1.5 pb-0.5 flex items-center justify-between gap-2 text-[11px] border-t ${isLightTheme ? "border-[#e5e5e5] text-[#6e6e6e]" : "border-[#2d2d2d] text-[#858585]"}`}>
                                                      <span>
                                                        {isShellExpanded
                                                          ? `Tüm satırlar gösteriliyor (${outLines.length} satır)`
                                                          : `… +${outLines.length - shellLimit} satır daha (toplam ${outLines.length} satır)`}
                                                      </span>
                                                      <button
                                                        type="button"
                                                        onClick={() => toggleToolExpand(shellExpandKey)}
                                                        className="px-2 py-0.5 rounded bg-sky-500/15 text-sky-400 hover:bg-sky-500/25 transition cursor-pointer shrink-0"
                                                      >
                                                        {isShellExpanded ? "Daralt" : `Tümünü göster (${outLines.length} satır)`}
                                                      </button>
                                                    </div>
                                                  )}
                                                </div>
                                              );
                                            })()}
                                            {errLines.length > 0 && (
                                              <div className={`py-1.5 border-t border-rose-500/25 bg-rose-500/[0.08] leading-[1.55] overflow-x-auto ${isLiveShell ? "" : "max-h-[200px] overflow-y-auto"}`}>
                                                {errLines.slice(isLiveShell ? -200 : 0).map((ln, li) => (
                                                  <div key={li} className="flex px-2.5">
                                                    <span className={vsGutterCls}>{li + 1}</span>
                                                    <span className="min-w-0 flex-1 whitespace-pre-wrap break-words text-[#f48771]">
                                                      {ln || " "}
                                                      {isLiveShell && li === Math.min(errLines.length, 200) - 1 && (
                                                        <span className="inline-block w-1.5 h-3.5 bg-rose-400 animate-pulse ml-0.5 align-middle rounded-sm" />
                                                      )}
                                                    </span>
                                                  </div>
                                                ))}
                                              </div>
                                            )}
                                          </div>
                                        </div>
                                      );
                                    }

                                    // 5) Diğer TÜM araçlar (directory_tree, dizin_listele, dosya_ara, grep, web_search, hafiza, todo, tarayici, MCP vb.)
                                    const activeArgsObj = parsedArgs || partialArgs;
                                    const argPairs =
                                      activeArgsObj && typeof activeArgsObj === "object" && !Array.isArray(activeArgsObj)
                                        ? Object.entries(activeArgsObj)
                                            .filter(([, v]) => v !== undefined && v !== null && String(v).trim() !== "")
                                            .slice(0, 6)
                                        : [];
                                    const longStreamingEntry =
                                      b.partial && argPairs.find(([, v]) => typeof v === "string" && (v.includes("\n") || v.length > 80));
                                    const outText = hasSplitStreams
                                      ? [b.stdout, b.stderr].filter(Boolean).join("\n")
                                      : (b.result || "");
                                    const isLiveGeneric = Boolean(b.partial || !b.done);
                                    const outLines = outText ? outText.replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n") : [];
                                    const streamLines = longStreamingEntry
                                      ? String(longStreamingEntry[1]).replace(/\r\n/g, "\n").split("\n")
                                      : [];
                                    const outputKind = detectGenericOutputKind(tName, outText);
                                    const badgeLineCount = outLines.length > 0 ? outLines.length : streamLines.length;
                                    return (
                                      <div className="p-2.5" data-testid="tool-generic-view">
                                        <div className={`${vsBoxCls} font-mono text-[11.5px]`}>
                                          {(argPairs.length > 0 || (b.args && !activeArgsObj) || badgeLineCount > 0 || isLiveGeneric) && (
                                            <div className={vsHeaderCls}>
                                              <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                                                {isLiveGeneric && (
                                                  <span className="px-1.5 py-0.5 rounded bg-sky-500/15 text-sky-400 text-[10px] animate-pulse shrink-0">
                                                    Akıyor…
                                                  </span>
                                                )}
                                                {argPairs.length > 0 ? (
                                                  argPairs.map(([k, v]) => {
                                                    const valStr = typeof v === "string" ? v : JSON.stringify(v);
                                                    return (
                                                      <span
                                                        key={k}
                                                        title={`${k}: ${valStr}`}
                                                        className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md border text-[10.5px] max-w-[260px] ${
                                                          isLightTheme
                                                            ? "bg-black/[0.04] border-black/[0.08]"
                                                            : "bg-white/[0.04] border-white/[0.08]"
                                                        }`}
                                                      >
                                                        <span className="text-[#9cdcfe] shrink-0">{k}:</span>
                                                        <span className={`${vs.bodyTextCls} truncate`}>{valStr}</span>
                                                      </span>
                                                    );
                                                  })
                                                ) : b.args && !activeArgsObj ? (
                                                  <span className={`${vs.bodyTextCls} truncate`}>{b.args}</span>
                                                ) : null}
                                                {badgeLineCount > 0 && (
                                                  <span className={`text-[10.5px] shrink-0 ${vs.mutedCls}`}>
                                                    · {badgeLineCount} satır
                                                  </span>
                                                )}
                                              </div>
                                              {outText && <CopyBtn text={outText} />}
                                            </div>
                                          )}
                                          {longStreamingEntry && !outText ? (
                                            <div className="py-1.5 leading-[1.6] overflow-x-auto">
                                              {streamLines.map((ln, li) => (
                                                <div key={li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                  <span className={vsGutterCls}>{li + 1}</span>
                                                  <span className={`whitespace-pre-wrap break-words ${vs.bodyTextCls}`}>
                                                    {ln || " "}
                                                    {li === streamLines.length - 1 && (
                                                      <span className="inline-block w-1.5 h-3.5 bg-sky-400 animate-pulse ml-0.5 align-middle rounded-sm" />
                                                    )}
                                                  </span>
                                                </div>
                                              ))}
                                            </div>
                                          ) : null}
                                          {outLines.length > 0 ? (() => {
                                            const genExpandKey = `g-${b.id || bi}`;
                                            const isGenExpanded = Boolean(expandedTools[genExpandKey]);
                                            const genLimit = 200;
                                            const genOffset = isLiveGeneric && outLines.length > genLimit ? outLines.length - genLimit : 0;
                                            const visibleOut = isLiveGeneric
                                              ? outLines.slice(genOffset)
                                              : (isGenExpanded ? outLines : outLines.slice(0, genLimit));
                                            const maxHCls = isGenExpanded ? "max-h-[520px]" : "max-h-[300px]";
                                            const expandFooter = !isLiveGeneric && outLines.length > genLimit ? (
                                              <div className={`px-3 pt-1.5 pb-0.5 flex items-center justify-between gap-2 text-[10.5px] border-t ${isLightTheme ? "border-[#e5e5e5] text-[#6e6e6e]" : "border-[#2d2d2d] text-[#858585]"}`}>
                                                <span>
                                                  {isGenExpanded
                                                    ? `Tüm satırlar gösteriliyor (${outLines.length} satır)`
                                                    : `… +${outLines.length - genLimit} satır daha (toplam ${outLines.length} satır)`}
                                                </span>
                                                <button
                                                  type="button"
                                                  onClick={() => toggleToolExpand(genExpandKey)}
                                                  className="px-2 py-0.5 rounded bg-sky-500/15 text-sky-400 hover:bg-sky-500/25 transition cursor-pointer shrink-0"
                                                >
                                                  {isGenExpanded ? "Daralt" : `Tümünü göster (${outLines.length} satır)`}
                                                </button>
                                              </div>
                                            ) : null;
                                            if (outputKind === "json") {
                                              return (
                                                <Highlight theme={prismTheme} code={visibleOut.join("\n")} language="json">
                                                  {({ tokens, getTokenProps }) => (
                                                    <div className={`py-1.5 leading-[1.6] overflow-x-auto overflow-y-auto ${maxHCls}`}>
                                                      {tokens.map((lineToks, li) => (
                                                        <div key={genOffset + li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                          <span className={vsGutterCls}>{genOffset + li + 1}</span>
                                                          <span className="whitespace-pre">
                                                            {lineToks.map((tok, ti) => (
                                                              <span key={ti} {...getTokenProps({ token: tok })} />
                                                            ))}
                                                          </span>
                                                        </div>
                                                      ))}
                                                      {expandFooter}
                                                    </div>
                                                  )}
                                                </Highlight>
                                              );
                                            }
                                            if (outputKind === "tree") {
                                              return (
                                                <div className={`py-1.5 leading-[1.6] overflow-x-auto overflow-y-auto ${maxHCls}`}>
                                                  {visibleOut.map((ln, li) => {
                                                    const parsedDir = parseDirListLine(ln);
                                                    if (parsedDir) {
                                                      const { isFolder, name, sizeBytes } = parsedDir;
                                                      const isCodeFile = /\.(rs|js|jsx|ts|tsx|py|go|java|c|cpp|h|cs|php|rb|swift|kt|vue|svelte)$/i.test(name);
                                                      const isConfigFile = /\.(json|toml|yaml|yml|env|ini|lock|xml|config)$/i.test(name);
                                                      const isDocFile = /\.(md|txt|pdf|docx|html|css|scss)$/i.test(name);
                                                      const nameCls = isFolder
                                                        ? (isLightTheme ? "text-[#0070c1] font-semibold" : "text-[#569cd6] font-semibold")
                                                        : isCodeFile
                                                        ? (isLightTheme ? "text-[#267f99]" : "text-[#4ec9b0]")
                                                        : isConfigFile
                                                        ? (isLightTheme ? "text-[#795e26]" : "text-[#dcdcaa]")
                                                        : isDocFile
                                                        ? (isLightTheme ? "text-[#af00db]" : "text-[#c586c0]")
                                                        : vs.bodyTextCls;
                                                      return (
                                                        <div key={genOffset + li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                          <span className={vsGutterCls}>{genOffset + li + 1}</span>
                                                          <span className={`w-9 select-none shrink-0 text-[10px] uppercase ${isFolder ? (isLightTheme ? "text-[#0070c1]" : "text-[#569cd6]") : vs.mutedCls}`}>
                                                            {isFolder ? "DIR" : "FILE"}
                                                          </span>
                                                          <span className={`whitespace-pre ${nameCls}`}>{isFolder ? `${name}/` : name}</span>
                                                          {!isFolder && (
                                                            <span className={`ml-3 text-[10.5px] shrink-0 ${vs.mutedCls}`}>
                                                              {sizeBytes >= 1024 * 1024
                                                                ? `${(sizeBytes / (1024 * 1024)).toFixed(1)} MB`
                                                                : sizeBytes >= 1024
                                                                ? `${(sizeBytes / 1024).toFixed(1)} KB`
                                                                : `${sizeBytes} B`}
                                                            </span>
                                                          )}
                                                        </div>
                                                      );
                                                    }
                                                    const mTree = ln.match(/^([\s│├└─|+\\`-]*)(.*)$/);
                                                    const prefix = mTree ? mTree[1] : "";
                                                    const item = mTree ? mTree[2] : ln;
                                                    const isFolder = /\/$|^\[(?:DIR|KLASÖR)\]|^d\s/i.test(item.trim());
                                                    const isCodeFile = /\.(rs|js|jsx|ts|tsx|py|go|java|c|cpp|h|cs|php|rb|swift|kt|vue|svelte)$/i.test(item.trim());
                                                    const isConfigFile = /\.(json|toml|yaml|yml|env|ini|lock|xml|config)$/i.test(item.trim());
                                                    const isDocFile = /\.(md|txt|pdf|docx|html|css|scss)$/i.test(item.trim());
                                                    const itemCls = isFolder
                                                      ? (isLightTheme ? "text-[#0070c1] font-semibold" : "text-[#569cd6] font-semibold")
                                                      : isCodeFile
                                                      ? (isLightTheme ? "text-[#267f99]" : "text-[#4ec9b0]")
                                                      : isConfigFile
                                                      ? (isLightTheme ? "text-[#795e26]" : "text-[#dcdcaa]")
                                                      : isDocFile
                                                      ? (isLightTheme ? "text-[#af00db]" : "text-[#c586c0]")
                                                      : vs.bodyTextCls;
                                                    return (
                                                      <div key={genOffset + li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                        <span className={vsGutterCls}>{genOffset + li + 1}</span>
                                                        <span className="whitespace-pre">
                                                          {prefix && <span className={vs.mutedCls}>{prefix}</span>}
                                                          <span className={itemCls}>{item || " "}</span>
                                                        </span>
                                                      </div>
                                                    );
                                                  })}
                                                  {expandFooter}
                                                </div>
                                              );
                                            }
                                            if (outputKind === "search") {
                                              return (
                                                <div className={`py-1.5 leading-[1.6] overflow-x-auto overflow-y-auto ${maxHCls}`}>
                                                  {visibleOut.map((ln, li) => {
                                                    const parsedSearch = parseSearchLine(ln);
                                                    return (
                                                      <div key={genOffset + li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                        <span className={vsGutterCls}>{genOffset + li + 1}</span>
                                                        {parsedSearch ? (
                                                          <span className="whitespace-pre-wrap break-words">
                                                            <span className={isLightTheme ? "text-[#267f99]" : "text-[#4ec9b0]"}>{parsedSearch.file}</span>
                                                            <span className={vs.mutedCls}>:</span>
                                                            <span className={isLightTheme ? "text-[#795e26] font-semibold" : "text-[#dcdcaa] font-semibold"}>{parsedSearch.lineNum}</span>
                                                            <span className={vs.mutedCls}>: </span>
                                                            <span className={vs.bodyTextCls}>{parsedSearch.content}</span>
                                                          </span>
                                                        ) : (
                                                          <span className={`whitespace-pre-wrap break-words ${vs.bodyTextCls}`}>{ln || " "}</span>
                                                        )}
                                                      </div>
                                                    );
                                                  })}
                                                  {expandFooter}
                                                </div>
                                              );
                                            }
                                            return (
                                              <div className={`py-1.5 leading-[1.6] overflow-x-auto overflow-y-auto ${maxHCls}`}>
                                                {visibleOut.map((ln, li) => (
                                                  <div key={genOffset + li} className={`flex px-2 ${vsRowHoverCls}`}>
                                                    <span className={vsGutterCls}>{genOffset + li + 1}</span>
                                                    <span className={`whitespace-pre-wrap break-words ${classifyTerminalLine(ln, isLightTheme)}`}>
                                                      {ln || " "}
                                                      {isLiveGeneric && li === visibleOut.length - 1 && (
                                                        <span className="inline-block w-1.5 h-3.5 bg-sky-400 animate-pulse ml-0.5 align-middle rounded-sm" />
                                                      )}
                                                    </span>
                                                  </div>
                                                ))}
                                                {expandFooter}
                                              </div>
                                            );
                                          })() : null}
                                        </div>
                                      </div>
                                    );
                                  })()}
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
                              headerClassName="px-3 py-1.5 text-[11px] text-[var(--warning-text)] flex items-center justify-between gap-2 select-none cursor-pointer hover:bg-[var(--bg-hover)] transition"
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
                              <LiveElapsed startTs={m.meta.startTs} />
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
                  </motion.div>
  );
}
