import React from 'react';
import { AnimatePresence, motion } from "framer-motion";
import { SPRING_SNAPPY } from "../common/MotionPrimitives.jsx";
import { CompareResults } from './CompareResults.jsx';
import { CompareForm } from './CompareForm.jsx';
import { CompareHeader } from './CompareHeader.jsx';
import { useRunCompare } from './useRunCompare.js';
import { useCompareState } from './useCompareState.js';

export default function CompareModal({ open, onClose, activeModel, models = [], onOpenCloud, theme = "dark" }) {
  const {
    options, prompt, running, abortRef, runIdRef, setRunning, setError, setResults, targetA, targetB,
    setAsked, openRef, results, asked, setTargetA, setTargetB, setPrompt, waited, cloudProviders, error,
  } = useCompareState({ open, onClose, models, activeModel });

  const resolveOpt = (val, id) => {
    const found = options.find((o) => o.value === val) || options[0];
    return {
      id,
      label: found.label,
      kind: found.kind,
      model: found.model,
      provider_id: found.provider_id,
    };
  };

  const { runCompare } = useRunCompare({
    prompt, running, abortRef, runIdRef, setRunning, setError, setResults, resolveOpt, targetA, targetB,
    setAsked, openRef,
  });

  const done = results.filter((r) => r.ok);
  const fastest = done.length > 1 ? done.reduce((a, b) => (b.ms < a.ms ? b : a)).id : "";
  const columns = results.length ? results : running ? asked : [];

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          key="compare-modal-backdrop"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16 }}
          className="fixed inset-0 z-[90] bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
          data-testid="compare-modal"
          onClick={(e) => {
            if (e.target === e.currentTarget) onClose();
          }}
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="Model Karşılaştırma"
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.975, y: 6 }}
            transition={SPRING_SNAPPY}
            className="glass-panel w-full max-w-[1040px] max-h-[88vh] rounded-3xl border border-[var(--border)] bg-[var(--bg-canvas)] flex flex-col overflow-hidden"
          >
        {/* Başlık — sol ikon (32px) ve sağ kapatma butonu (32px) tam simetrik, 20px yatay hiza */}
        <CompareHeader onClose={onClose} />

        {/* Kontrol Alanı — 20px yatay hiza, eşit 2 sütunlu model seçici */}
        <CompareForm
          {...{
            targetA, running, setTargetA, options, targetB, setTargetB, prompt, setPrompt, runCompare,
            waited, cloudProviders, onOpenCloud, error,
          }}
        />

        {/* Sonuç Alanı — 20px yatay hiza, eşit 2 kolonlu kart ızgarası */}
        <CompareResults columns={columns} fastest={fastest} theme={theme} />
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
