import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";
import StrataUpdatePanel from "./StrataUpdatePanel.jsx";

/** Ekranın köşesindeki güncelleme kartı. */
export default function StrataUpdateToast({ strata, visible, rightOffset = 0 }) {
  return (
    <AnimatePresence>
      {visible && (
        <motion.div
          initial={{ opacity: 0, y: -12, scale: 0.96 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: -8, scale: 0.96 }}
          transition={SPRING_SNAPPY}
          style={{ right: rightOffset + 20 }}
          className="fixed top-14 z-[85] w-[384px] max-w-[calc(100vw-2rem)] max-h-[calc(100vh-5rem)] overflow-y-auto rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-elevated)]/95 backdrop-blur-xl shadow-[0_18px_48px_-14px_rgba(0,0,0,0.48),inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <StrataUpdatePanel strata={strata} />
        </motion.div>
      )}
    </AnimatePresence>
  );
}
