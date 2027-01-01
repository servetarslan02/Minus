import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";
import StrataUpdatePanel from "./StrataUpdatePanel.jsx";

/** Sohbetin köşesindeki güncelleme kartı. */
export default function StrataUpdateToast({ visible, rightOffset = 0, ...panel }) {
  return (
    <AnimatePresence>
      {visible && (
        <motion.div initial={{ opacity: 0, y: -10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -8 }} transition={SPRING_SNAPPY} style={{ right: rightOffset + 18 }} className="upd-card">
          <StrataUpdatePanel {...panel} />
        </motion.div>
      )}
    </AnimatePresence>
  );
}
