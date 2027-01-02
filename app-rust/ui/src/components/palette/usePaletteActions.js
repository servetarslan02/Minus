import { useMemo } from 'react';
import { SquarePen, FolderArchive, Sun, Moon, MessageSquare, Cpu, Sliders, BookOpen } from 'lucide-react';
import { api } from '../../api.js';
import { shortAge } from '../../utils/app/sessionGroups.js';
import { modelTitle } from '../../utils/engine/pickModels.js';
import { findSettings } from '../../utils/app/settingPlaces.js';
import { ALL_TABS } from '../studio/studioTabsConfig.js';
import { foldTr } from '../../utils/chat/chatHelpers.js';
import { GROUPS, STUDIO_ICON } from './CommandPalette.jsx';

// Paletteki komutlar: sohbetler, modeller, beceriler.
export function usePaletteActions({
  onNewChat, toast, theme, onToggleTheme, sessions, onOpenSession, models, onActivateModel, query,
  onOpenStudio, skills, onInsertText,
}) {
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
  return { actions };
}
