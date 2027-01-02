import { Plus, Search, X, SlidersHorizontal, Check } from 'lucide-react';
import { PanelButton } from '../../drawers/SidePanel.jsx';
import { AnimatePresence, motion } from 'framer-motion';
import { FILTERS } from './ChatSidebar.jsx';

// Yeni sohbet, arama ve süzgeç.
export function SidebarTop({
  newChat, sbSearch, setSbSearch, filterPopRef, filterPopOpen, sbFilter, setFilterPopOpen, setSbFilter,
  filterCounts,
}) {
  return (
    <div className="sb-top">
      <button type="button" onClick={newChat} className="sb-new">
        <Plus className="w-4 h-4 shrink-0" aria-hidden="true" />
        <span>Yeni görüşme</span>
      </button>
      <div className="sb-find">
        <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
        <input
          data-testid="sidebar-search-input"
          aria-label="Görüşmelerde ara"
          value={sbSearch}
          onChange={(e) => setSbSearch(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && setSbSearch("")}
          placeholder="Görüşmelerde ara"
        />
        {sbSearch && <PanelButton icon={X} label="Aramayı temizle" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => setSbSearch("")} />}
        <div ref={filterPopRef} className="relative">
          <PanelButton
            icon={SlidersHorizontal}
            label="Görüşmeleri süz"
            data-testid="sidebar-filter-btn"
            aria-expanded={filterPopOpen}
            active={sbFilter !== "all" || filterPopOpen}
            className="!w-7 !h-7"
            iconClassName="!w-3.5 !h-3.5"
            onClick={() => setFilterPopOpen((v) => !v)}
          />
          <AnimatePresence>
            {filterPopOpen && (
              <motion.div
                data-testid="sidebar-filter-popover"
                initial={{ opacity: 0, y: -4 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -3 }}
                transition={{ duration: 0.12 }}
                className="panel-menu absolute right-0 top-9 w-[184px]"
              >
                {FILTERS.map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    aria-pressed={sbFilter === opt.id}
                    onClick={() => {
                      setSbFilter(opt.id);
                      setFilterPopOpen(false);
                    }}
                    className="panel-menu-item w-full text-left hover:bg-[var(--bg-hover)]"
                  >
                    <span className="w-3.5 shrink-0">{sbFilter === opt.id && <Check className="w-3.5 h-3.5 text-[var(--accent-text)]" aria-hidden="true" />}</span>
                    <span className="flex-1">{opt.label}</span>
                    <span className="text-[12px] tabular text-[var(--text-muted)]">{filterCounts[opt.id]}</span>
                  </button>
                ))}
              </motion.div>
            )}
          </AnimatePresence>
        </div>
      </div>
    </div>
  );
}
