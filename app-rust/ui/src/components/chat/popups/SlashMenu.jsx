import { motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';

// / komut listesi.
export function SlashMenu({
  slashPopRef, filteredCommands, slashIdx, setSlashIdx, setSlashOpen, setInput, runBuiltinSlashCommand,
  inputRef,
}) {
  return (
    <motion.div
      ref={slashPopRef}
      key="slash-menu"
      initial={{ opacity: 0, y: 8, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, y: 6, scale: 0.98 }}
      transition={SPRING_SNAPPY}
      className="glass-panel backdrop-blur-xl absolute bottom-full left-0 right-0 mb-2.5 max-h-72 overflow-y-auto rounded-2xl p-1.5 space-y-0.5 z-40"
    >
      <div className="px-2.5 py-1.5 flex items-center justify-between text-[12.5px] font-semibold text-[var(--text-primary)]">
        <span>Komutlar</span>
        <span className="font-normal text-[12px] text-[var(--text-muted)]">Ok tuşlarıyla seç, Enter ile çalıştır</span>
      </div>
      {filteredCommands.map((cmd, ci) => {
        const isSel = ci === Math.min(slashIdx, filteredCommands.length - 1);
        return (
          <button
            key={cmd.key}
            data-slash-idx={ci}
            type="button"
            onMouseEnter={() => setSlashIdx(ci)}
            onClick={() => {
              setSlashOpen(false);
              setSlashIdx(0);
              if (cmd.kind === "action") {
                setInput("");
                runBuiltinSlashCommand(cmd.key);
              } else {
                setInput(`/${cmd.key} `);
                inputRef.current?.focus();
              }
            }}
            className={`w-full text-left px-3 py-2 rounded-xl text-xs flex items-center justify-between gap-2.5 cursor-pointer transition ${
              isSel
                ? "glass-btn-accent text-[var(--text-primary)]"
                : "border border-transparent hover:bg-[var(--bg-hover)]"
            }`}
          >
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="font-mono font-semibold text-[var(--accent-text)] shrink-0">
                /{cmd.key}
              </span>
              <span className="text-[var(--text-secondary)] truncate">{cmd.desc}</span>
            </div>
            {cmd.badge && (
              <span className="text-[11px] font-mono px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-muted)] shrink-0">
                {cmd.badge}
              </span>
            )}
          </button>
        );
      })}
    </motion.div>
  );
}
