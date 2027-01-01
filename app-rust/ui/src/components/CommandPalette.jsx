import React, { useEffect, useMemo, useRef, useState } from "react";
import { Archive, BookOpen, Cpu, MessageSquare, Moon, Search, SquarePen, Sun } from "lucide-react";
import { api } from "../api.js";
import { foldTr } from "../utils/chatHelpers.js";
import { modelTitle } from "../utils/pickModels.js";
import Modal from "./Modal.jsx";
import { shortAge } from "../utils/sessionGroups.js";
import { MODULE, SECTION, SECTIONS, findSettings } from "./settings/sections.js";

/** Arama boşken her türden gösterilen öğe sayısı. */
// Yazınca da hiçbir öbek ötekileri listeden itmez.
const BUSY = { "Sohbetler": 7, "Modeller": 8, "Beceriler": 8, "Ayarlar": 8 };
const IDLE = { "Sohbetler": 8, "Modeller": 4, "Beceriler": 4, "Ayarlar": 6 };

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
    api("/api/skills?compact=1")
      .then((d) => {
        if (!cancelled) setSkills(d.skills || []);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open]);

  const visibleActions = useMemo(() => {
    const words = foldTr(query).split(/\s+/).filter(Boolean);
    const matches = (it) => words.every((w) => foldTr(`${it.label} ${it.meta || ""} ${it.group}`).includes(w));
    const groups = [
      [
        { group: "İşlemler", id: "act-new", label: "Yeni sohbet", meta: "Ctrl+N", icon: SquarePen, run: () => onNewChat?.() },
        { group: "İşlemler", id: "act-theme", label: theme === "dark" ? "Açık temaya geç" : "Koyu temaya geç", icon: theme === "dark" ? Sun : Moon, run: () => onToggleTheme?.() },
        {
          group: "İşlemler",
          id: "act-backup",
          label: "Tam yedek al",
          icon: Archive,
          run: async () => {
            try {
              const r = await api("/api/maintenance/backup-all", { method: "POST", timeoutMs: 0, body: "{}" });
              toast?.(r.ok ? `Yedek alındı: ${r.files_copied} dosya.` : r.error, r.ok ? "ok" : "err");
            } catch (e) {
              toast?.(e.message, "err");
            }
          },
        },
      ].filter(matches),
      sessions.map((s) => ({ group: "Sohbetler", id: `sess-${s.id}`, label: s.title || "Yeni sohbet", meta: shortAge(s), icon: MessageSquare, run: () => onOpenSession?.(s.id) })).filter(matches),
      models.filter((m) => m.kind !== "embedding").map((m) => ({ group: "Modeller", id: `model-${m.id}-${m.path}`, label: modelTitle(m), meta: [m.quant, m.size_gb && `${Number(m.size_gb).toLocaleString("tr-TR")} GB`].filter(Boolean).join(", "), icon: Cpu, run: () => onActivateModel?.(m) })).filter(matches),
      (words.length ? findSettings(query, 8) : SECTIONS.map((p) => ({ section: p.id, module: "", id: "", label: p.label }))).map((x) => {
        const look = x.module ? MODULE[x.module] : SECTION[x.section];
        return { group: "Ayarlar", id: `set-${x.section}-${x.module}-${x.id}`, label: x.label, meta: x.module ? x.where : "", icon: look.icon, run: () => onOpenStudio?.(x.module || x.section) };
      }),
      skills.map((s) => ({ group: "Beceriler", id: `skill-${s.name}`, label: `@${s.name}`, meta: s.description || "", icon: BookOpen, run: () => onInsertText?.(`@${s.name} `) })).filter(matches),
    ];
    const actions = groups.flatMap((g) => g.slice(0, (words.length ? BUSY : IDLE)[g[0]?.group] ?? g.length));
    return actions.slice(0, 40);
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

  const at = Math.min(selIdx, visibleActions.length - 1);
  const onKeyDown = (e) => {
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (step && visibleActions.length) {
      e.preventDefault();
      navByKeyRef.current = true;
      setSelIdx((i) => (Math.min(i, visibleActions.length - 1) + step + visibleActions.length) % visibleActions.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      execute(visibleActions[at]);
    }
  };
  return (
    <Modal open={open} onClose={onClose} label="Komut paleti" place="top" className="modal-palette" onOpenAutoFocus={(e) => { e.preventDefault(); inputRef.current?.focus(); }}>
      <div className="palette-search">
        <Search className="w-4 h-4 shrink-0" aria-hidden="true" />
        <input ref={inputRef} value={query} role="combobox" aria-label="Ara" aria-expanded="true" aria-controls="palette-list" aria-activedescendant={visibleActions.length ? `palette-${at}` : undefined} onChange={(e) => setQuery(e.target.value)} onKeyDown={onKeyDown} placeholder="Sohbet, model, beceri ya da ayar ara" />
      </div>
      <div ref={listRef} id="palette-list" role="listbox" aria-label="Sonuçlar" className="palette-list">
        {visibleActions.length === 0 && <p className="px-3 py-10 text-center text-[var(--text-muted)]">{`"${query}" bulunamadı`}</p>}
        {visibleActions.map((it, idx) => (
          <React.Fragment key={it.id}>
            {(idx === 0 || visibleActions[idx - 1].group !== it.group) && <div className="palette-group">{it.group}</div>}
            <button id={`palette-${idx}`} data-cmdp-idx={idx} type="button" role="option" aria-selected={idx === at} tabIndex={-1} className="palette-item" onMouseMove={() => setSelIdx(idx)} onClick={() => execute(it)}>
              <it.icon className="w-4 h-4 shrink-0" aria-hidden="true" />
              <span className="min-w-0 flex-1 truncate">{it.label}</span>
              {it.meta && <span className="palette-meta">{it.meta}</span>}
            </button>
          </React.Fragment>
        ))}
      </div>
    </Modal>
  );
}
