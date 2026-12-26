import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Minimize2 } from "lucide-react";
import { fmtCtx } from "../../api.js";
import { EASE_OUT_EXPO, SPRING_SNAPPY } from "../MotionPrimitives.jsx";
export default function ContextRing({
  streaming,
  slots,
  sessionCtx,
  maxCtx,
  messages = [],
  cachedTokens = 0,
  onCompact,
  compacting = false,
  canCompact = false,
}) {
  const [hovered, setHovered] = useState(false);
  const [pinned, setPinned] = useState(false);
  const wrapRef = useRef(null);

  useEffect(() => {
    if (!pinned) return;
    const onDocClick = (e) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target)) setPinned(false);
    };
    const onKey = (e) => {
      if (e.key === "Escape") setPinned(false);
    };
    document.addEventListener("mousedown", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, [pinned]);

  const activeLimit = Number(slots?.n_ctx || 0) || maxCtx || 0;
  const livePast = streaming ? Number(slots?.n_past || 0) : 0;
  const livePrompt = streaming ? Number(slots?.n_prompt_tokens || 0) : 0;
  const liveDecoded = streaming ? Number(slots?.n_decoded || 0) : 0;
  const liveCtx = livePast > 0 ? livePast : livePrompt > 0 ? livePrompt + liveDecoded : 0;
  const rawCtx = streaming ? Math.max(liveCtx, sessionCtx || 0) : (sessionCtx || 0);
  const currentCtx = activeLimit > 0 ? Math.min(rawCtx, activeLimit) : rawCtx;
  if (activeLimit <= 0) return null;

  const effectiveCached = streaming
    ? Math.max(
        Number(cachedTokens || 0),
        Number(slots?.n_prompt_tokens_cache || 0),
        Number(slots?.strata_live?.reused || 0)
      )
    : currentCtx > 0
      ? Number(cachedTokens || 0)
      : 0;
  const rawHitRate = streaming ? slots?.strata_last?.hit_rate : null;
  const cacheHitPct =
    typeof rawHitRate === "number" && Number.isFinite(rawHitRate) && rawHitRate > 0
      ? Math.min(100, Math.round(rawHitRate <= 1 ? rawHitRate * 100 : rawHitRate))
      : effectiveCached > 0 && (livePrompt > 0 || currentCtx > 0)
        ? Math.min(100, Math.round((effectiveCached / (livePrompt || currentCtx)) * 100))
        : 0;
  const isReading = streaming && slots?.phase === "reading";
  const prefillDone = Number(slots?.strata_live?.prompt_done || slots?.n_prompt_tokens_processed || 0);
  const prefillTotal = Number(slots?.strata_live?.prompt_total || slots?.n_prompt_tokens || 0);

  // BPE-duyarlı token tahmini (ASCII ~4 krk/tok, kod/JSON ~2.4 krk/tok, Türkçe/UTF-8 ~1.9 krk/tok)
  const estimateTextTokens = (text) => {
    if (!text) return 0;
    let units = 0;
    for (let i = 0; i < text.length; i++) {
      const code = text.charCodeAt(i);
      if (code > 127) {
        units += 52;
      } else if (
        (code >= 48 && code <= 57) ||
        (code >= 65 && code <= 90) ||
        (code >= 97 && code <= 122) ||
        code === 32
      ) {
        units += 25;
      } else {
        units += 42;
      }
    }
    return Math.ceil(units / 100);
  };

  let estUser = 0;
  let estAssistant = 0;
  let estThink = 0;
  let estTool = 0;
  for (const m of messages) {
    if (m.role === "user") {
      estUser += 4 + estimateTextTokens(m.content || "") + (m.image ? 256 : 0);
    } else if (m.role === "assistant") {
      estAssistant += 4;
      if (Array.isArray(m.blocks) && m.blocks.length > 0) {
        for (const b of m.blocks) {
          if (b.type === "text") {
            estAssistant += estimateTextTokens(b.text || "");
          } else if (b.type === "reasoning" || b.type === "think") {
            estThink += estimateTextTokens(b.text || "");
          } else if (b.type === "tool") {
            const argsStr =
              typeof b.args === "string" ? b.args : JSON.stringify(b.args || {});
            // b.result zaten stdout+stderr birleşimidir; çift sayımı önlemek için yalnızca biri alınır.
            const rawOut =
              b.result || [b.stdout, b.stderr, b.out].filter(Boolean).join("\n");
            // Offload edilen dev çıktılar LLM bağlamına yalnızca ~2400 karakter önizleme olarak girer.
            const ctxOut =
              b.offloaded_path && rawOut.length > 2400
                ? rawOut.slice(0, 2400)
                : rawOut;
            estTool +=
              16 +
              estimateTextTokens(b.name || "") +
              estimateTextTokens(argsStr) +
              estimateTextTokens(ctxOut);
          }
        }
      } else {
        estAssistant += estimateTextTokens(m.content || "");
      }
    }
  }
  const estChatSum = estUser + estAssistant + estThink + estTool;

  let tokSystem = 0;
  let tokUser = estUser;
  let tokAssistant = estAssistant;
  let tokThink = estThink;
  let tokTool = estTool;

  if (currentCtx > 0) {
    if (estChatSum === 0) {
      tokSystem = currentCtx;
    } else if (currentCtx > estChatSum) {
      tokSystem = currentCtx - estChatSum;
    } else {
      // Sıkıştırma/pencere sonrası estChatSum > currentCtx olsa bile sistem + araç şeması asla 0 değildir.
      const sysFloor = currentCtx >= 800 ? Math.min(Math.round(currentCtx * 0.16), 3200) : 0;
      tokSystem = sysFloor;
      const chatBudget = Math.max(0, currentCtx - sysFloor);
      const scale = chatBudget / estChatSum;
      tokUser = Math.round(estUser * scale);
      tokAssistant = Math.round(estAssistant * scale);
      tokThink = Math.round(estThink * scale);
      tokTool = Math.max(0, chatBudget - tokUser - tokAssistant - tokThink);
    }
  }

  const totalUsed = currentCtx > 0 ? currentCtx : estChatSum;
  const pct = Math.min(100, Math.round((totalUsed / activeLimit) * 100));
  const remaining = Math.max(0, activeLimit - totalUsed);
  const isDanger = pct >= 85;
  const isWarn = pct >= 65 && pct < 85;
  const statusColor = isDanger ? "var(--danger-text)" : isWarn ? "var(--warning-text)" : "var(--text-secondary)";

  const categories = [
    { id: "sys", label: "Sistem & Araç Şeması", tokens: tokSystem, color: "#9b8afb" },
    { id: "user", label: "Kullanıcı Mesajları", tokens: tokUser, color: "#56b4e9" },
    { id: "asst", label: "Asistan Yanıtları", tokens: tokAssistant, color: "#34d399" },
    { id: "think", label: "Düşünme (Reasoning)", tokens: tokThink, color: "#f0b44c" },
    { id: "tool", label: "Araç Çıktıları", tokens: tokTool, color: "#e86068" },
  ];
  const activeCats = categories.filter((c) => c.tokens > 0);
  const showCard = hovered || pinned;

  return (
    <div
      ref={wrapRef}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className="relative shrink-0 select-none"
    >
      {/* Yatay mini çok-renkli bağlam çubuğu tetikleyicisi */}
      <button
        type="button"
        onClick={() => setPinned((p) => !p)}
        style={{
          boxShadow: "var(--surface-highlight)",
          borderColor: pinned
            ? "var(--border-strong)"
            : isDanger
              ? "var(--danger-border)"
              : isWarn
                ? "var(--warning-border)"
                : undefined,
        }}
        className="h-8 px-2.5 rounded-lg border border-[var(--border)] hover:border-[var(--border-strong)] bg-[var(--bg-canvas)]/70 hover:bg-[var(--bg-hover)] flex items-center gap-2 transition cursor-pointer"
        aria-label={`Bağlam kullanımı %${pct}`}
      >
        <div className="w-12 h-1.5 rounded-full bg-[var(--bg-sidebar)] border border-[var(--border-subtle)] overflow-hidden flex">
          {activeCats.map((c) => {
            const w = Math.max(2, (c.tokens / activeLimit) * 100);
            return (
              <div
                key={c.id}
                style={{ width: `${w}%`, backgroundColor: c.color }}
                className="h-full first:rounded-l-full last:rounded-r-full"
              />
            );
          })}
        </div>
        <span
          className="text-[11px] font-mono font-semibold tabular leading-none"
          style={{ color: statusColor }}
        >
          %{pct}
        </span>
      </button>

      {/* Claude Code /context tarzı detaylı dağılım kartı */}
      <AnimatePresence>
        {showCard && (
          <motion.div
            key="ctx-popover"
            initial={{ opacity: 0, y: 6, scale: 0.96 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 4, scale: 0.96 }}
            transition={SPRING_SNAPPY}
            className="glass-panel absolute bottom-full right-0 mb-2.5 w-[312px] p-3.5 rounded-2xl z-50 space-y-3"
          >
            <div className="flex items-center justify-between gap-2">
              <div>
                <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
                  Bağlam Kullanımı
                </div>
                <div className="text-[11px] font-mono tabular text-[var(--text-muted)] mt-0.5">
                  {totalUsed.toLocaleString()} / {fmtCtx(activeLimit)} token
                </div>
              </div>
              <span
                className="text-[15px] font-mono font-bold tabular"
                style={{ color: isDanger ? "var(--danger)" : isWarn ? "var(--warning)" : "var(--text-primary)" }}
              >
                %{pct}
              </span>
            </div>

            {/* Çok renkli segmentli doluluk çubuğu */}
            <div className="h-2.5 w-full rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] overflow-hidden flex gap-[1px] p-[1px]">
              {activeCats.map((c) => {
                const w = Math.max(1.5, (c.tokens / activeLimit) * 100);
                return (
                  <motion.div
                    key={c.id}
                    initial={{ width: 0 }}
                    animate={{ width: `${w}%` }}
                    transition={{ duration: 0.3, ease: EASE_OUT_EXPO }}
                    style={{ backgroundColor: c.color }}
                    className="h-full first:rounded-l-full last:rounded-r-full"
                    title={`${c.label}: ${c.tokens.toLocaleString()} tok`}
                  />
                );
              })}
            </div>

            {/* Kategori bazlı harcama listesi */}
            <div className="space-y-1.5">
              {categories.map((c) => {
                const catPct = activeLimit > 0 ? ((c.tokens / activeLimit) * 100).toFixed(1) : "0.0";
                const empty = c.tokens <= 0;
                return (
                  <div
                    key={c.id}
                    className={`flex items-center justify-between gap-2 text-[11.5px] ${
                      empty ? "opacity-45" : ""
                    }`}
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <span
                        className="w-2 h-2 rounded-[3px] shrink-0"
                        style={{ backgroundColor: c.color }}
                      />
                      <span className="text-[var(--text-secondary)] truncate">{c.label}</span>
                    </div>
                    <div className="flex items-center gap-2 font-mono tabular shrink-0">
                      <span className="text-[var(--text-primary)] font-medium">
                        {c.tokens > 0 ? fmtCtx(c.tokens) : "0"}
                      </span>
                      <span className="text-[10px] text-[var(--text-muted)] w-10 text-right">
                        %{catPct}
                      </span>
                    </div>
                  </div>
                );
              })}

              <div className="flex items-center justify-between gap-2 text-[11.5px] pt-1.5 border-t border-[var(--border-subtle)]">
                <div className="flex items-center gap-2 min-w-0">
                  <span className="w-2 h-2 rounded-[3px] bg-[var(--bg-canvas)] border border-[var(--border-strong)] shrink-0" />
                  <span className="text-[var(--text-muted)]">Boş Alan</span>
                </div>
                <div className="flex items-center gap-2 font-mono tabular shrink-0">
                  <span className="text-[var(--text-secondary)] font-medium">{fmtCtx(remaining)}</span>
                  <span className="text-[10px] text-[var(--text-muted)] w-10 text-right">
                    %{activeLimit > 0 ? Math.max(0, 100 - (totalUsed / activeLimit) * 100).toFixed(1) : "0.0"}
                  </span>
                </div>
              </div>
            </div>

            {isReading && prefillTotal > 0 && (
              <div className="space-y-1 px-2.5 py-1.5 rounded-lg bg-[var(--bg-canvas)]/75 border border-[var(--border-subtle)]">
                <div className="flex items-center justify-between text-[10.5px] font-mono tabular text-[var(--text-secondary)]">
                  <span>Okunuyor (Prefill)</span>
                  <span className="text-[var(--text-primary)] font-semibold">
                    {fmtCtx(Math.min(prefillDone, prefillTotal))} / {fmtCtx(prefillTotal)}
                  </span>
                </div>
                <div className="h-1 w-full rounded-full bg-[var(--bg-sidebar)] overflow-hidden">
                  <div
                    className="h-full rounded-full bg-[#56b4e9] transition-all duration-200"
                    style={{ width: `${Math.min(100, Math.round((prefillDone / prefillTotal) * 100))}%` }}
                  />
                </div>
              </div>
            )}

            {effectiveCached > 0 && (
              <div className="flex items-center justify-between text-[10.5px] font-mono tabular px-2.5 py-1.5 rounded-lg bg-[var(--bg-canvas)]/75 border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                <span>KV Önbellek (Cache)</span>
                <span className="text-[var(--success-text)] font-semibold">
                  {fmtCtx(effectiveCached)} tok{cacheHitPct > 0 ? ` (%${cacheHitPct})` : ""}
                </span>
              </div>
            )}

            {onCompact && (
              <button
                type="button"
                disabled={streaming || compacting || !canCompact}
                onClick={() => {
                  setPinned(false);
                  onCompact();
                }}
                className={`w-full h-8 px-3 rounded-xl inline-flex items-center justify-center gap-1.5 text-[11.5px] font-semibold transition cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed ${
                  pct >= 75
                    ? "glass-btn-accent"
                    : "glass-btn text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                }`}
                title="Eski mesajları özetleyip veritabanında kalıcı sıkıştır"
              >
                <Minimize2 className="w-3.5 h-3.5" />
                {compacting
                  ? "Sıkıştırılıyor…"
                  : pct >= 75
                  ? `Bağlamı Sıkıştır (%${pct})`
                  : "Bağlamı Sıkıştır"}
              </button>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export const EFFORT_OPTIONS = [
  {
    id: "off",
    label: "Kapalı",
    short: "Kapalı",
    desc: "Düşünme kapalı · en hızlı doğrudan yanıt",
    level: 0,
    fillPct: 0,
    color: "var(--text-muted)",
    glow: "none",
    barBg: "var(--border-strong)",
    isMax: false,
  },
  {
    id: "low",
    label: "Düşük",
    short: "Düşük",
    desc: "Hafif muhakeme · kısa ve dengeli düşünme",
    level: 1,
    fillPct: 33,
    color: "#56b4e9",
    glow: "0 0 12px -2px rgba(86, 180, 233, 0.36)",
    barBg: "linear-gradient(90deg, #56b4e9, #7cc4fa)",
    isMax: false,
  },
  {
    id: "high",
    label: "Yüksek",
    short: "Yüksek",
    desc: "Derin analiz · adım adım doğrulama",
    level: 2,
    fillPct: 67,
    color: "#f0b44c",
    glow: "0 0 14px -2px rgba(240, 180, 76, 0.40)",
    barBg: "linear-gradient(90deg, #f0b44c, #ee8c58, #e86068)",
    isMax: false,
  },
  {
    id: "xhigh",
    label: "xhigh",
    short: "xhigh",
    desc: "Ultrathink · maksimum muhakeme derinliği",
    level: 3,
    fillPct: 100,
    color: "#9b8afb",
    glow: "0 0 18px -2px rgba(155, 138, 251, 0.48)",
    barBg: "linear-gradient(90deg, #9b8afb, #e879a9, #f0b44c, #56b4e9)",
    isMax: true,
  },
];

// Claude Code tarzı yatay kademeli efor çubuğu ve xhigh prizma ışıltı efekti
