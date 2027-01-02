import { useEffect, useRef, useState, useEffectEvent } from 'react';
import { AnimatePresence } from 'framer-motion';
import { api } from "../../api.js";
import { ALL_TABS } from "../studio/studioTabsConfig.js";
import { PaletteDialog } from './PaletteDialog.jsx';
import { usePaletteActions } from './usePaletteActions.js';

export const STUDIO_ICON = Object.fromEntries(ALL_TABS.map((x) => [x.id, x.icon]));

/** Grupların sırası ve kaç satır gösterildikleri: boşken kısa, aranınca uzun. */
export const GROUPS = { "Hızlı İşlemler": [3, 3], "Son Sohbetler": [8, 7], Modeller: [4, 8], Ayarlar: [8, 8], Beceriler: [4, 8] };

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

  const { actions } = usePaletteActions({
    onNewChat, toast, theme, onToggleTheme, sessions, onOpenSession, models, onActivateModel, query,
    onOpenStudio, skills, onInsertText,
  });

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
        <PaletteDialog
          key="cmdp-backdrop"
          onClose={onClose}
          inputRef={inputRef}
          query={query}
          setQuery={setQuery}
          actions={actions}
          navByKeyRef={navByKeyRef}
          setSelIdx={setSelIdx}
          execute={execute}
          selIdx={selIdx}
          listRef={listRef}
        />
      )}
    </AnimatePresence>
  );
}
