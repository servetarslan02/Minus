import React, { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  Search,
  SquarePen,
  Cpu,
  BookOpen,
  MessageSquare,
  Sliders,
  Wrench,
  Brain,
  CheckSquare,
  Terminal,
  Sparkles,
  Sun,
  Moon,
  FolderArchive,
  X,
  ArrowRight,
} from "lucide-react";
import { api } from "../api.js";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

const STUDIO_ITEMS = [
  { id: "models", label: "Modeller & Context", icon: Cpu },
  { id: "v4hub", label: "v4 Hub & Proxy (RAG / Bulut Embed)", icon: Sparkles },
  { id: "agent", label: "Ajan & Kurallar", icon: Sliders },
  { id: "tools", label: "Araçlar & MCP", icon: Wrench },
  { id: "skills", label: "Beceriler", icon: BookOpen },
  { id: "memory", label: "Hafıza & Kayıtlar", icon: Brain },
  { id: "notes", label: "Notlar & Görevler", icon: CheckSquare },
  { id: "system", label: "Sistem, Konsol & Dosya Geçmişi", icon: Terminal },
];

export default function CommandPalette({
  open,
  onClose,
  sessions = [],
  models = [],
  theme,
  onToggleTheme,
  onNewChat,
  onOpenSession,
  onOpenStudio,
  onActivateModel,
  onInsertText,
  toast,
}) {
  const [query, setQuery] = useState("");
  const [skills, setSkills] = useState([]);
  const [selIdx, setSelIdx] = useState(0);
  const inputRef = useRef(null);
  const listRef = useRef(null);
  const navByKeyRef = useRef(false);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setQuery("");
    setSelIdx(0);
    const focusTimer = setTimeout(() => inputRef.current?.focus(), 20);
    const onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose?.();
      }
    };
    window.addEventListener("keydown", onKey);
    api("/api/skills?compact=1")
      .then((d) => {
        if (!cancelled) setSkills(d.skills || []);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      clearTimeout(focusTimer);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, onClose]);

  const actions = useMemo(() => {
    const out = [
      {
        group: "Hızlı İşlemler",
        id: "act-new",
        label: "Yeni Sohbet Başlat",
        meta: "Ctrl+N",
        icon: SquarePen,
        run: () => onNewChat?.(),
      },
      {
        group: "Hızlı İşlemler",
        id: "act-backup",
        label: "Tam Yedek Al (Hafıza, Beceriler, Notlar, Ayarlar)",
        meta: "Yedek",
        icon: FolderArchive,
        run: async () => {
          try {
            const r = await api("/api/maintenance/backup-all", { method: "POST", timeoutMs: 0, body: "{}" });
            toast?.(r.ok ? `Tam yedek alındı (${r.files_copied} dosya).` : r.error, r.ok ? "ok" : "err");
          } catch (e) {
            toast?.(e.message, "err");
          }
        },
      },
      {
        group: "Hızlı İşlemler",
        id: "act-theme",
        label: theme === "dark" ? "Açık Temaya Geç" : "Koyu Temaya Geç",
        meta: "Tema",
        icon: theme === "dark" ? Sun : Moon,
        run: () => onToggleTheme?.(),
      },
    ];

    for (const st of STUDIO_ITEMS) {
      out.push({
        group: "Stüdyo Sekmeleri",
        id: `studio-${st.id}`,
        label: st.label,
        meta: "Stüdyo",
        icon: st.icon,
        run: () => onOpenStudio?.(st.id),
      });
    }

    for (const m of models.filter((x) => x.kind !== "embedding")) {
      out.push({
        group: "Modeller",
        id: `model-${m.id}-${m.path}`,
        label: m.name || m.id,
        meta: `${m.quant || "GGUF"} · ${m.size_gb || "?"} GB`,
        icon: Cpu,
        run: () => onActivateModel?.(m),
      });
    }

    for (const s of skills) {
      out.push({
        group: "Beceriler (@skill)",
        id: `skill-${s.name}`,
        label: `@${s.name}`,
        meta: s.description || "Beceri çağır",
        icon: BookOpen,
        run: () => onInsertText?.(`@${s.name} `),
      });
    }

    for (const ss of sessions) {
      out.push({
        group: "Son Sohbetler",
        id: `sess-${ss.id}`,
        label: ss.title || "Yeni sohbet",
        meta: String(ss.created_at || "").slice(0, 10),
        icon: MessageSquare,
        run: () => onOpenSession?.(ss.id),
      });
    }

    const q = query.trim().toLocaleLowerCase("tr-TR");
    if (!q) return out;
    return out.filter(
      (it) =>
        it.label.toLocaleLowerCase("tr-TR").includes(q) ||
        String(it.meta || "").toLocaleLowerCase("tr-TR").includes(q) ||
        it.group.toLocaleLowerCase("tr-TR").includes(q)
    );
  }, [query, sessions, models, skills, theme, onNewChat, onToggleTheme, onOpenStudio, onActivateModel, onInsertText, onOpenSession, toast]);

  const visibleActions = useMemo(() => actions.slice(0, 40), [actions]);

  useEffect(() => {
    setSelIdx(0);
  }, [query]);

  useEffect(() => {
    if (!open || !navByKeyRef.current) return;
    navByKeyRef.current = false;
    const container = listRef.current;
    if (!container) return;
    if (selIdx === 0) {
      container.scrollTop = 0;
      return;
    }
    const el = container.querySelector(`[data-cmdp-idx="${selIdx}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [open, selIdx]);

  const execute = (item) => {
    if (!item) return;
    onClose?.();
    item.run?.();
  };

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          key="cmdp-backdrop"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.14 }}
          onClick={onClose}
          className="fixed inset-0 z-[95] bg-black/55 backdrop-blur-[2px] flex items-start justify-center pt-[12vh] px-4"
        >
          <motion.div
            key="cmdp-dialog"
            role="dialog"
            aria-modal="true"
            aria-label="Komut Paleti"
            initial={{ opacity: 0, scale: 0.96, y: -10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: -6 }}
            transition={SPRING_SNAPPY}
            onClick={(e) => e.stopPropagation()}
            className="glass-modal w-full max-w-[600px] rounded-2xl overflow-hidden"
          >
            <div className="h-[52px] flex items-center gap-3 px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/40">
              <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
                <Search className="w-4 h-4" />
              </span>
              <input
                ref={inputRef}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    onClose?.();
                  } else if (e.key === "ArrowDown" && visibleActions.length) {
                    e.preventDefault();
                    navByKeyRef.current = true;
                    setSelIdx((i) => (i + 1) % visibleActions.length);
                  } else if (e.key === "ArrowUp" && visibleActions.length) {
                    e.preventDefault();
                    navByKeyRef.current = true;
                    setSelIdx((i) => (i - 1 + visibleActions.length) % visibleActions.length);
                  } else if (e.key === "Enter" && visibleActions.length) {
                    e.preventDefault();
                    execute(visibleActions[Math.min(selIdx, visibleActions.length - 1)]);
                  }
                }}
                placeholder="Sohbet, model, @beceri, stüdyo sekmesi veya komut ara…"
                className="flex-1 min-w-0 bg-transparent text-[13.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
              />
              <button
                type="button"
                onClick={onClose}
                className="glass-btn w-8 h-8 rounded-xl flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0"
                title="Kapat (Esc)"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div ref={listRef} className="max-h-[420px] overflow-y-auto p-2 space-y-0.5">
              {visibleActions.length === 0 ? (
                <div className="py-12 text-center text-xs text-[var(--text-muted)]">
                  Eşleşen öğe bulunamadı.
                </div>
              ) : (
                visibleActions.map((it, idx) => {
                  const Icon = it.icon;
                  const active = idx === Math.min(selIdx, visibleActions.length - 1);
                  const showGroup = idx === 0 || visibleActions[idx - 1].group !== it.group;
                  return (
                    <React.Fragment key={it.id}>
                      {showGroup && (
                        <div
                          className={`px-2 ${
                            idx === 0 ? "pt-1" : "pt-3"
                          } pb-1 text-[10px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)]`}
                        >
                          {it.group}
                        </div>
                      )}
                      <button
                        data-cmdp-idx={idx}
                        type="button"
                        onMouseEnter={() => setSelIdx(idx)}
                        onClick={() => execute(it)}
                        className={`w-full flex items-center justify-between gap-3 px-2 py-2 rounded-xl text-left transition cursor-pointer ${
                          active
                            ? "glass-btn-accent text-[var(--text-primary)]"
                            : "border border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                        }`}
                      >
                        <div className="flex items-center gap-2.5 min-w-0">
                          <Icon className={`w-4 h-4 shrink-0 ${active ? "text-[var(--accent-text)]" : "text-[var(--text-muted)]"}`} />
                          <span className="text-[12.5px] font-medium truncate">{it.label}</span>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          {it.meta && (
                            <span className="text-[10.5px] font-mono tabular text-[var(--text-muted)] truncate max-w-[160px] px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
                              {it.meta}
                            </span>
                          )}
                          <ArrowRight
                            className={`w-3.5 h-3.5 text-[var(--accent-text)] transition-opacity duration-150 shrink-0 ${
                              active ? "opacity-100" : "opacity-0"
                            }`}
                          />
                        </div>
                      </button>
                    </React.Fragment>
                  );
                })
              )}
            </div>

            <div className="px-4 py-2.5 border-t border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/50 backdrop-blur-md flex items-center justify-between text-[10.5px] font-mono text-[var(--text-muted)]">
              <span>↑↓ gezin · Enter çalıştır · Esc kapat</span>
              <span className="px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                Ctrl+P
              </span>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
