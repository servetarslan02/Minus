import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Activity, Check, Copy, ListTodo, NotebookPen, ShieldCheck, Sparkles } from "lucide-react";
import { SPRING_SNAPPY } from "../../common/MotionPrimitives.jsx";
import { EFFORT_OPTIONS } from "../composer/ContextRing.jsx";
import { effortOf } from "../../../utils/engine/effort.js";
import { formatDuration } from "../../../utils/chat/chatHelpers.js";
export function EffortToggle({ value, onChange, streaming = false, qwen4 = false }) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef(null);
  const normalized = value === "none" ? "off" : value;
  const current = EFFORT_OPTIONS.find((o) => o.id === normalized) || EFFORT_OPTIONS[3];

  useEffect(() => {
    if (!open) return;
    const onDocClick = (e) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target)) setOpen(false);
    };
    const onKey = (e) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return (
    <div ref={wrapRef} className="@2xl:relative shrink-0">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        className="composer-pill"
        title={
          streaming
            ? "Düşünme eforunu ayarla (mevcut yanıt bitince devreye girer)"
            : "Düşünme eforunu ayarla"
        }
      >
        {/* Yatay kademe noktaları */}
        <span className="inline-flex items-center gap-1" aria-hidden="true">
          {[1, 2, 3, 4].map((step) => {
            const lit = current.level >= step;
            return (
              <span
                key={step}
                style={{
                  background:
                    lit && current.isMax
                      ? step === 1
                        ? "#9b8afb"
                        : step === 2
                          ? "#e879a9"
                          : step === 3
                            ? "#f0b44c"
                            : "#56b4e9"
                      : lit
                        ? current.color
                        : "var(--border-strong)",
                  opacity: lit ? 1 : 0.4,
                }}
                className="w-1.5 h-1.5 rounded-full transition-all duration-200"
              />
            );
          })}
        </span>
        <span
          className={`hidden @lg:inline leading-none tracking-[-0.01em] ${
            current.isMax ? "ultrathink-text" : ""
          }`}
          style={!current.isMax ? { color: current.level > 0 ? current.color : "var(--text-secondary)" } : undefined}
        >
          {current.label}
        </span>
      </button>

      {/* Yatay Claude Code tarzı efor rayı */}
      <AnimatePresence>
        {open && (
          <motion.div
            key="effort-horizontal-panel"
            initial={{ opacity: 0, y: 8, scale: 0.96 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 5, scale: 0.96 }}
            transition={SPRING_SNAPPY}
            className="glass-panel absolute bottom-full right-0 mb-2.5 w-[408px] max-w-full @2xl:max-w-none p-3 rounded-2xl z-50 space-y-2.5"
          >
            <div className="flex items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5">
                <Sparkles
                  className="w-3.5 h-3.5"
                  style={{ color: current.color }}
                />
                <span className="text-[13px] font-semibold text-[var(--text-primary)]">
                  Düşünme eforu
                </span>
              </div>
              <span
                className={`text-[13px] font-semibold ${current.isMax ? "ultrathink-text" : ""}`}
                style={!current.isMax ? { color: current.color } : undefined}
              >
                {current.label}
              </span>
            </div>

            {/* Yatay 6-kademeli kayan seçici (Off / Auto / Low / Medium / High / X-High) */}
            <div className="relative grid grid-cols-6 gap-1 p-1 rounded-xl bg-[var(--bg-canvas)]/45 border border-[var(--border-subtle)]">
              {EFFORT_OPTIONS.map((opt) => {
                const active = opt.id === current.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => onChange(opt.id)}
                    className={`relative h-8 rounded-lg text-[11px] font-semibold transition cursor-pointer z-10 flex items-center justify-center ${
                      active
                        ? "text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-secondary)]"
                    }`}
                  >
                    {active && (
                      <motion.span
                        layoutId="effort-active-thumb"
                        transition={SPRING_SNAPPY}
                        style={{
                          boxShadow: opt.glow,
                          borderColor: opt.isMax
                            ? "rgba(192, 132, 252, 0.55)"
                            : opt.level > 0
                              ? opt.color
                              : "var(--border-strong)",
                        }}
                        className={`absolute inset-0 rounded-lg border bg-[var(--bg-surface)]/80 -z-10 ${
                          opt.isMax ? "ultrathink-pill" : ""
                        }`}
                      />
                    )}
                    <span
                      className={active && opt.isMax ? "ultrathink-text font-bold" : ""}
                      style={active && !opt.isMax && opt.level > 0 ? { color: opt.color } : undefined}
                    >
                      {opt.short}
                    </span>
                  </button>
                );
              })}
            </div>

            {/* Kademeli enerji çubuğu — xhigh'da prizma akışı */}
            <div className="h-1.5 w-full rounded-full bg-[var(--bg-canvas)]/45 border border-[var(--border-subtle)] overflow-hidden">
              <motion.div
                initial={false}
                animate={{ width: `${Math.max(current.level === 0 ? 4 : 0, current.fillPct)}%` }}
                transition={{ type: "spring", stiffness: 180, damping: 24 }}
                style={!current.isMax ? { background: current.barBg } : undefined}
                className={`h-full rounded-full ${current.isMax ? "ultrathink-bar" : ""}`}
              />
            </div>
            <p className="px-0.5 text-[11.5px] leading-snug text-[var(--text-muted)]">
              {qwen4 && current.id === "medium" ? "Bu modelde High ile aynı." : effortOf(current.id).desc}
              {streaming && " Değişiklik sıradaki yanıtta geçerli olur."}
            </p>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export function LiveElapsed({ startTs }) {
  const [mountedAt] = useState(() => Date.now());
  const [now, setNow] = useState(mountedAt);
  useEffect(() => {
    const iv = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(iv);
  }, []);
  const elapsedMs = Math.max(0, now - (startTs || mountedAt));
  return <span>{formatDuration(elapsedMs, { showZero: true })}</span>;
}

export function CopyBtn({ text }) {
  const [ok, setOk] = useState(false);
  const timerRef = useRef(null);
  useEffect(() => () => clearTimeout(timerRef.current), []);
  const handleCopy = async () => {
    const val = text || "";
    try {
      await navigator.clipboard.writeText(val);
    } catch {
      try {
        const ta = document.createElement("textarea");
        ta.value = val;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        document.execCommand("copy");
        ta.remove();
      } catch {}
    }
    setOk(true);
    clearTimeout(timerRef.current);
    timerRef.current = setTimeout(() => setOk(false), 1400);
  };
  return (
    <button
      type="button"
      onClick={handleCopy}
      className="inline-flex items-center gap-1.5 px-2 py-1 rounded-md text-[11.5px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
    >
      {ok ? (
        <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
      ) : (
        <Copy className="w-3.5 h-3.5" />
      )}
      {ok ? "Kopyalandı" : "Kopyala"}
    </button>
  );
}

export function AutoScrollPane({ as: Tag = "div", contentKey, className = "", children }) {
  const paneRef = useRef(null);
  const stickRef = useRef(true);
  const lastTopRef = useRef(0);
  const lockUntilRef = useRef(0);

  const handleScroll = () => {
    const el = paneRef.current;
    if (!el) return;
    const now = Date.now();
    const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (el.scrollTop < lastTopRef.current - 1) {
      stickRef.current = false;
      lockUntilRef.current = now + 280;
    } else if (el.scrollTop > lastTopRef.current + 1 && dist <= 12 && now >= lockUntilRef.current) {
      stickRef.current = true;
    }
    lastTopRef.current = el.scrollTop;
  };

  const handleWheel = (e) => {
    if (e.deltaY < 0) {
      stickRef.current = false;
      lockUntilRef.current = Date.now() + 280;
    }
  };

  useEffect(() => {
    const el = paneRef.current;
    if (el && stickRef.current && Date.now() >= lockUntilRef.current) {
      el.scrollTop = el.scrollHeight;
      lastTopRef.current = el.scrollTop;
    }
  }, [contentKey]);

  return (
    <Tag ref={paneRef} onScroll={handleScroll} onWheel={handleWheel} className={className}>
      {children}
    </Tag>
  );
}

export const QUICK_PROMPTS = [
  { title: "Sistem durumu", desc: "Ekran kartı, bellek ve motorlar", cmd: "/durum", icon: Activity, tone: "accent" },
  { title: "Windows bakımı", desc: "Temizlik ve hız denetimi", cmd: "/bakim", icon: ShieldCheck, tone: "success" },
  { title: "Notlarım", desc: "Kaydettiğin notlar", cmd: "/notlar", icon: NotebookPen, tone: "warning" },
  { title: "Yapılacaklar", desc: "Açık işlerin", cmd: "/yapilacaklar", icon: ListTodo, tone: "info" },
];

