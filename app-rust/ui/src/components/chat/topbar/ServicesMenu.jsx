import { StatusDot, Button } from '../../common/ui.jsx';
import { AnimatePresence, motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';
import { engineList } from '../../../utils/engine/engines.js';
import { Square, Play } from 'lucide-react';

// Motor ve servislerin durumu.
export function ServicesMenu({
  svcPopRef, setSvcPopOpen, setModelPopOpen, engineState, svcPopOpen, strataUpdating, status, modelReady,
  streaming, modelsData, showStrataUpdate, busySvc, setBusySvc, quickSvc,
}) {
  return (
    <div ref={svcPopRef} className="relative">
      <button
        type="button"
        onClick={() => {
          setSvcPopOpen((v) => !v);
          setModelPopOpen(false);
        }}
        title={`Motor: ${engineState}`}
        aria-label={`Motor: ${engineState}`}
        aria-expanded={Boolean(svcPopOpen)}
        className="inline-flex items-center gap-1.5 h-7 px-2 rounded-lg text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
      >
        <StatusDot
          state={strataUpdating ? "warn" : !status ? "off" : modelReady ? "on" : "warn"}
          pulse={Boolean(strataUpdating || (modelReady && streaming))}
          className="w-1.5 h-1.5"
        />
        <span className="hidden @xl:inline">{engineState}</span>
      </button>

      <AnimatePresence>
        {svcPopOpen && (
          <motion.div
            key="svc-pop"
            initial={{ opacity: 0, y: -6, scale: 0.97 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -4, scale: 0.97 }}
            transition={SPRING_SNAPPY}
            className="glass-panel absolute top-10 right-0 w-72 rounded-2xl p-2 z-50 space-y-1.5"
          >
            <div className="px-2 py-1 text-[13px] font-semibold text-[var(--text-primary)]">
              Motorlar
            </div>
            {engineList(status, modelsData).map(({ id: key, name, running: up, port, usable, note }) => {
              const updating = strataUpdating && key === "strata";
              return (
              <div
                key={key}
                className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-[var(--bg-sidebar)] border border-[var(--border-subtle)]"
              >
                <div className="flex items-center gap-2 min-w-0">
                  <StatusDot state={updating ? "warn" : up ? "on" : "off"} pulse={Boolean(updating)} className="w-1.5 h-1.5" />
                  <div className="min-w-0">
                    <div className="text-xs font-medium text-[var(--text-primary)] truncate">
                      {name}
                    </div>
                    <div className="text-[11px] font-mono text-[var(--text-muted)]">
                      {updating ? "güncelleniyor" : usable ? (port ? `:${port}` : up ? "çalışıyor" : "kapalı") : note}
                    </div>
                  </div>
                </div>
                {updating ? (
                  <Button size="xs" className="!h-7 !rounded-lg shrink-0" onClick={() => { setSvcPopOpen(false); showStrataUpdate(); }}>Göster</Button>
                ) : usable && <Button
                  size="xs"
                  variant={up ? "danger" : "accentSoft"}
                  disabled={busySvc === key}
                  onClick={async () => {
                    if (busySvc === key) return;
                    setBusySvc(key);
                    try {
                      await quickSvc(key, up ? "stop" : "start");
                    } finally {
                      setBusySvc(null);
                    }
                  }}
                  className="!h-7 !rounded-lg shrink-0"
                >
                  {up ? (
                    <Square className="w-2.5 h-2.5 fill-current" />
                  ) : (
                    <Play className="w-2.5 h-2.5 fill-current" />
                  )}
                  {busySvc === key ? "Bekle" : up ? "Durdur" : "Başlat"}
                </Button>}
              </div>
              );
            })}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
