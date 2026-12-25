import React, { useId, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { ChevronRight } from "lucide-react";

export const SPRING_SNAPPY = { type: "spring", stiffness: 460, damping: 34, mass: 0.7 };
export const SPRING_SOFT = { type: "spring", stiffness: 320, damping: 30, mass: 0.85 };
export const EASE_OUT_EXPO = [0.22, 1, 0.36, 1];

export function AnimatedCollapse({ open, children, className = "" }) {
  return (
    <AnimatePresence initial={false}>
      {open ? (
        <motion.div
          key="collapse-body"
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          transition={{ duration: 0.22, ease: EASE_OUT_EXPO }}
          className={`overflow-hidden ${className}`}
        >
          {children}
        </motion.div>
      ) : null}
    </AnimatePresence>
  );
}

/**
 * Ham <details> yerine akıcı yükseklik + chevron animasyonlu kart.
 * - defaultOpen: başlangıçta açık mı (Düşünme süreci = true, Araç kartı = false)
 * - forceOpen: canlı yazım (b.partial) sırasında otomatik açık tut, bitince kullanıcı elle açmadıysa yumuşakça kapat.
 */
export function AnimatedAccordionCard({
  defaultOpen = false,
  forceOpen = false,
  className = "",
  style,
  headerClassName = "",
  chevronClassName = "text-[var(--text-muted)]",
  renderHeader,
  children,
}) {
  const [userOpen, setUserOpen] = useState(null);
  const open = userOpen !== null ? userOpen : defaultOpen || forceOpen;
  const id = useId();

  return (
    <motion.div
      initial={{ opacity: 0, y: 6, scale: 0.99 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={{ duration: 0.2, ease: EASE_OUT_EXPO }}
      style={style}
      className={className}
    >
      <button
        type="button"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setUserOpen((prev) => !(prev !== null ? prev : defaultOpen || forceOpen))}
        className={`w-full text-left ${headerClassName}`}
      >
        {renderHeader(
          <motion.span
            animate={{ rotate: open ? 90 : 0 }}
            transition={{ duration: 0.18, ease: EASE_OUT_EXPO }}
            className={`inline-flex items-center justify-center shrink-0 ${chevronClassName}`}
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </motion.span>,
          open
        )}
      </button>
      <div id={id}>
        <AnimatedCollapse open={open}>{children}</AnimatedCollapse>
      </div>
    </motion.div>
  );
}
