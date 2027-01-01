import React, { useEffect, useMemo, useRef, useState, useEffectEvent } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  Search,
  SquarePen,
  Cpu,
  BookOpen,
  MessageSquare,
  Sliders,
  Sun,
  Moon,
  FolderArchive,
  X,
  ArrowRight,
} from "lucide-react";
import { api } from "../api.js";
import { foldTr } from "../utils/chatHelpers.js";
import { modelTitle } from "../utils/pickModels.js";
import { shortAge } from "../utils/sessionGroups.js";
import { findSettings } from "../utils/settingPlaces.js";
import { ALL_TABS } from "./studio/studioTabsConfig.js";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

const STUDIO_ICON = Object.fromEntries(ALL_TABS.map((x) => [x.id, x.icon]));

/** Grupların sırası ve kaç satır gösterildikleri: boşken kısa, aranınca uzun. */
const GROUPS = { "Hızlı İşlemler": [3, 3], "Son Sohbetler": [8, 7], Modeller: [4, 8], Ayarlar: [8, 8], Beceriler: [4, 8] };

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

  const close = useEffectEvent(() => onClose?.());

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setQuery("");
    setSelIdx(0);
    const focusTimer = setTimeout(() => inputRef.current?.focus(), 20);
    const onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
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
  }, [open]);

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
            toast?.(r.ok ? `Yedek alındı: ${r.files_copied} dosya.` : r.error || "Yedek alınamadı.", r.ok ? "ok" : "err");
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

    for (const ss of sessions) {
      out.push({
        group: "Son Sohbetler",
        id: `sess-${ss.id}`,
        label: ss.title || "Yeni sohbet",
        meta: shortAge(ss),
        icon: MessageSquare,
        run: () => onOpenSession?.(ss.id),
      });
    }

    for (const m of models.filter((x) => x.kind !== "embedding")) {
      out.push({
        group: "Modeller",
        id: `model-${m.id}-${m.path}`,
        label: modelTitle(m),
        meta: [m.quant, m.size_gb && `${m.size_gb} GB`].filter(Boolean).join(" · "),
        icon: Cpu,
        run: () => onActivateModel?.(m),
      });
    }

    const settings = query.trim()
      ? findSettings(query, GROUPS.Ayarlar[1]).map((x) => ({ id: x.place + x.label, place: x.place, label: x.label, meta: x.where, icon: STUDIO_ICON[x.place.split(/[/#]/)[0]] || Sliders }))
      : ALL_TABS.map((x) => ({ ...x, place: x.id, meta: "Ayarlar" }));
    for (const x of settings) {
      out.push({ group: "Ayarlar", found: true, id: `studio-${x.id}`, label: x.label, meta: x.meta, icon: x.icon, run: () => onOpenStudio?.(x.place) });
    }

    for (const s of skills) {
      out.push({
        group: "Beceriler",
        id: `skill-${s.name}`,
        label: `@${s.name}`,
        meta: s.description || "Beceri çağır",
        icon: BookOpen,
        run: () => onInsertText?.(`@${s.name} `),
      });
    }

    const words = foldTr(query).split(/\s+/).filter(Boolean);
    const shown = {};
    return out.filter((it) => {
      const hay = foldTr(`${it.label} ${it.meta || ""} ${it.group}`);
      if (!it.found && !words.every((w) => hay.includes(w))) return false;
      shown[it.group] = (shown[it.group] || 0) + 1;
      return shown[it.group] <= GROUPS[it.group][words.length ? 1 : 0];
    });
  }, [query, sessions, models, skills, theme, onNewChat, onToggleTheme, onOpenStudio, onActivateModel, onInsertText, onOpenSession, toast]);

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
                  } else if (e.key === "ArrowDown" && actions.length) {
                    e.preventDefault();
                    navByKeyRef.current = true;
                    setSelIdx((i) => (i + 1) % actions.length);
                  } else if (e.key === "ArrowUp" && actions.length) {
                    e.preventDefault();
                    navByKeyRef.current = true;
                    setSelIdx((i) => (i - 1 + actions.length) % actions.length);
                  } else if (e.key === "Enter" && actions.length) {
                    e.preventDefault();
                    execute(actions[Math.min(selIdx, actions.length - 1)]);
                  }
                }}
                placeholder="Sohbet, model, ayar, @beceri veya komut ara…"
                className="flex-1 min-w-0 bg-transparent text-[13.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] !outline-none"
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
              {actions.length === 0 ? (
                <div className="py-12 text-center text-xs text-[var(--text-muted)]">
                  Eşleşen öğe bulunamadı.
                </div>
              ) : (
                actions.map((it, idx) => {
                  const Icon = it.icon;
                  const active = idx === Math.min(selIdx, actions.length - 1);
                  const showGroup = idx === 0 || actions[idx - 1].group !== it.group;
                  return (
                    <React.Fragment key={it.id}>
                      {showGroup && (
                        <div
                          className={`px-2 ${
                            idx === 0 ? "pt-1" : "pt-3"
                          } pb-1 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)]`}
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
                            <span className="text-[11px] font-mono tabular text-[var(--text-muted)] truncate max-w-[160px] px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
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

            <div className="px-4 py-2.5 border-t border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/50 backdrop-blur-md flex items-center justify-between text-[11px] font-mono text-[var(--text-muted)]">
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
