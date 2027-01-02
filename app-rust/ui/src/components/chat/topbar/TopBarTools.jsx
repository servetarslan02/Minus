import { Volume2, VolumeX, Search, Sun, Moon, Download, PanelRight } from 'lucide-react';
import { motion, AnimatePresence } from 'framer-motion';
import { SPRING_SNAPPY, EASE_OUT_EXPO } from '../../common/MotionPrimitives.jsx';

// Üst çubuktaki araç düğmeleri.
export function TopBarTools({
  toggleAutoSpeak, autoSpeak, setCmdOpen, setTheme, theme, messages, exportChatMarkdown,
  toggleOverviewOpen, overviewOpen, rightSplitOpen,
}) {
  return (
    <div className="inline-flex items-center gap-0.5 h-7">
      <button
        type="button"
        onClick={toggleAutoSpeak}
        className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer transition ${
          autoSpeak
            ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
            : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
        }`}
        title={
          autoSpeak
            ? "Yanıtlar sesli okunuyor, kapatmak için tıkla"
            : "Yanıtları sesli oku"
        }
      >
        {autoSpeak ? <Volume2 className="w-3.5 h-3.5" /> : <VolumeX className="w-3.5 h-3.5" />}
      </button>

      <span className="hidden @md:block w-px h-3.5 bg-[var(--border)] mx-0.5" />

      <button
        type="button"
        onClick={() => setCmdOpen(true)}
        className="inline-flex items-center gap-1 h-7 px-2 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
        title="Sohbet, model ya da ayar ara (Ctrl+P)"
      >
        <Search className="w-3.5 h-3.5" />
        <span className="hidden @2xl:inline font-mono text-[11px] opacity-80">Ctrl+P</span>
      </button>

      <span className="w-px h-3.5 bg-[var(--border)] mx-0.5" />

      <motion.button
        type="button"
        whileTap={{ scale: 0.92 }}
        transition={SPRING_SNAPPY}
        onClick={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
        className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer overflow-hidden transition"
        title={theme === "dark" ? "Açık temaya geç" : "Koyu temaya geç"}
      >
        <AnimatePresence mode="wait" initial={false}>
          <motion.span
            key={theme}
            initial={{ opacity: 0, rotate: -45, scale: 0.7 }}
            animate={{ opacity: 1, rotate: 0, scale: 1 }}
            exit={{ opacity: 0, rotate: 45, scale: 0.7 }}
            transition={{ duration: 0.16, ease: EASE_OUT_EXPO }}
            className="flex items-center justify-center"
          >
            {theme === "dark" ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
          </motion.span>
        </AnimatePresence>
      </motion.button>

      {messages.length > 0 && (
        <button
          type="button"
          onClick={exportChatMarkdown}
          className="w-7 h-7 rounded-lg hidden @lg:flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
          title="Sohbeti dosyaya kaydet"
          aria-label="Sohbeti dosyaya kaydet"
        >
          <Download className="w-3.5 h-3.5" />
        </button>
      )}

      <span className="w-px h-3.5 bg-[var(--border)] mx-0.5" />

      <button
          type="button"
          data-testid="overview-toggle-btn"
          onClick={toggleOverviewOpen}
          className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer transition ${
            overviewOpen && !rightSplitOpen
              ? "bg-[var(--bg-active)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
          }`}
          title={overviewOpen ? "Genel Bakış panelini gizle" : "Genel Bakış panelini aç"}
        >
          <PanelRight className="w-3.5 h-3.5" />
        </button>
    </div>
  );
}
