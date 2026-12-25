import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Sparkles, X, ArrowRight, Image as ImageIcon } from "lucide-react";
import { MinusLogo } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { QUICK_PROMPTS } from "./ChatWidgets.jsx";

export default function ChatWelcome({ ctx }) {
  const { greeting, sendMessage } = ctx;
  return (
    <>
              <motion.div
                initial={{ opacity: 0, y: 14 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ duration: 0.34, ease: EASE_OUT_EXPO }}
                className="my-auto flex flex-col items-center text-center py-8 px-2 relative"
              >
                <div className="relative mb-5">
                  <div
                    style={{
                      background:
                        "radial-gradient(circle, var(--accent-soft) 0%, transparent 72%)",
                    }}
                    className="pointer-events-none absolute -inset-10 rounded-full blur-2xl"
                  />
                  <MinusLogo size={54} className="relative rounded-[16px] shadow-lg" />
                </div>
                <div className="glass-btn-accent inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-[11px] font-medium mb-3">
                  <Sparkles className="w-3 h-3" />
                  <span>{greeting}</span>
                </div>
                <motion.h1
                  initial={{ opacity: 0, y: 8 }}
                  animate={{ opacity: 1, y: 0 }}
                  transition={{ duration: 0.28, delay: 0.05, ease: EASE_OUT_EXPO }}
                  className="glass-heading text-[30px] sm:text-[36px] font-semibold mb-8 leading-tight"
                >
                  Nasıl yardımcı olabilirim?
                </motion.h1>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 w-full max-w-[580px] text-left">
                  {QUICK_PROMPTS.map((q, qi) => {
                    const Icon = q.icon;
                    const toneMap = {
                      accent: {
                        bg: "var(--accent-soft)",
                        border: "var(--accent-border)",
                        color: "var(--accent-text)",
                      },
                      success: {
                        bg: "var(--success-soft)",
                        border: "var(--success-border)",
                        color: "var(--success-text)",
                      },
                      warning: {
                        bg: "var(--warning-soft)",
                        border: "var(--warning-border)",
                        color: "var(--warning-text)",
                      },
                      info: {
                        bg: "var(--info-soft)",
                        border: "var(--info-border)",
                        color: "var(--info-text)",
                      },
                    };
                    const st = toneMap[q.tone] || toneMap.accent;
                    return (
                      <motion.button
                        key={q.cmd}
                        type="button"
                        initial={{ opacity: 0, y: 10 }}
                        animate={{ opacity: 1, y: 0 }}
                        whileHover={{ y: -2 }}
                        whileTap={{ scale: 0.985 }}
                        transition={{
                          duration: 0.22,
                          delay: 0.12 + qi * 0.045,
                          ease: EASE_OUT_EXPO,
                        }}
                        onClick={() => sendMessage(q.cmd)}
                        className="group p-4 rounded-2xl surface-card cursor-pointer flex items-start gap-3.5"
                      >
                        <div
                          style={{
                            background: st.bg,
                            borderColor: st.border,
                            color: st.color,
                          }}
                          className="w-9 h-9 rounded-lg border flex items-center justify-center shrink-0"
                        >
                          <Icon className="w-4 h-4" />
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                              {q.title}
                            </span>
                            <ArrowRight className="w-3.5 h-3.5 text-[var(--text-muted)] opacity-0 -translate-x-1 group-hover:opacity-100 group-hover:translate-x-0 group-hover:text-[var(--accent-text)] transition shrink-0" />
                          </div>
                          <div className="text-[11.5px] text-[var(--text-muted)] mt-0.5 truncate">
                            {q.desc}
                          </div>
                          <div className="mt-2">
                            <span className="inline-block text-[10px] font-mono px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)]/45 border border-[var(--border-subtle)] text-[var(--text-muted)] group-hover:text-[var(--text-secondary)]">
                              {q.cmd}
                            </span>
                          </div>
                        </div>
                      </motion.button>
                    );
                  })}
                </div>

                <div className="mt-7 flex flex-wrap items-center justify-center gap-2 text-[11px] text-[var(--text-muted)]">
                  <span className="glass-btn inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full">
                    <span className="font-mono text-[10px] text-[var(--text-secondary)]">/</span>
                    Hızlı komutlar
                  </span>
                  <span className="glass-btn inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full">
                    <ImageIcon className="w-3 h-3 text-[var(--text-secondary)]" />
                    Görsel sürükle veya yapıştır
                  </span>
                  <span className="glass-btn inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full">
                    <span className="font-mono text-[10px] text-[var(--text-secondary)]">Ctrl+K</span>
                    Stüdyo
                  </span>
                </div>
              </motion.div>
    </>
  );
}
