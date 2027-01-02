import { motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';
import { FileCode2 } from 'lucide-react';

// @ ile dosya ya da simge seçimi.
export function AtFileMenu({ atPopRef, atFiles, atIdx, atHoverRef, setAtIdx, pickWorkspaceFile }) {
  return (
    <motion.div
      ref={atPopRef}
      key="at-file-menu"
      initial={{ opacity: 0, y: 8, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, y: 6, scale: 0.98 }}
      transition={SPRING_SNAPPY}
      className="glass-panel backdrop-blur-xl absolute bottom-full left-0 right-0 mb-2.5 max-h-64 overflow-y-auto rounded-2xl p-1.5 space-y-0.5 z-40"
    >
      <div className="px-2.5 py-1.5 flex items-center justify-between text-[11px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
        <span className="inline-flex items-center gap-1.5">
          <FileCode2 className="w-3 h-3 text-[var(--accent-text)]" />
          Dosya ya da koddan ad (@)
        </span>
        <span className="font-mono opacity-75">↑↓ seç · Enter ekle · Esc kapat</span>
      </div>
      {atFiles.length === 0 ? (
        <div className="px-3 py-3 text-xs text-[var(--text-muted)] text-center">
          Eşleşen dosya yok.
        </div>
      ) : (
        atFiles.map((f, i) => {
          const isSel = i === Math.min(Math.max(0, atIdx), atFiles.length - 1);
          return (
          <button
            key={f.isSymbol ? `sym:${f.path}:${f.line}:${f.name}` : f.path}
            data-at-idx={i}
            type="button"
            data-testid={f.isSymbol ? "at-symbol-item" : "at-file-item"}
            onMouseEnter={() => {
              atHoverRef.current = true;
              setAtIdx(i);
            }}
            onClick={() => pickWorkspaceFile(f)}
            className={`w-full text-left px-3 py-2 rounded-xl flex items-center justify-between gap-2 text-xs font-mono cursor-pointer transition ${
              isSel
                ? "glass-btn-accent text-[var(--text-primary)]"
                : "border border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
            }`}
          >
            {f.isSymbol ? (
              <>
                <span className="inline-flex items-center gap-1.5 min-w-0">
                  <span className="px-1.5 py-0.5 rounded bg-[var(--accent-soft)] text-[var(--accent-text)] text-[11px] uppercase font-bold shrink-0">
                    {f.kind}
                  </span>
                  <span className="font-semibold truncate">{f.name}</span>
                  <span className="text-[11px] opacity-60 truncate">
                    {f.rel}:{f.line}
                  </span>
                </span>
                <span className="text-[11px] text-[var(--success-text)] shrink-0">sembol</span>
              </>
            ) : (
              <>
                <span className="truncate">{f.rel}</span>
                <span className="text-[11px] opacity-65 shrink-0">
                  {Math.max(1, Math.round((f.size || 0) / 1024)).toLocaleString("tr-TR")} KB
                </span>
              </>
            )}
          </button>
          );
        })
      )}
    </motion.div>
  );
}
