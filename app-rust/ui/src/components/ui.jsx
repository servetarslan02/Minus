import React, { useSyncExternalStore } from "react";
import { motion } from "framer-motion";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

const root = () => document.documentElement;
const subscribeTheme = (notify) => {
  const obs = new MutationObserver(notify);
  obs.observe(root(), { attributes: true, attributeFilter: ["data-theme"] });
  return () => obs.disconnect();
};

/** Açık temada mıyız? CSS'in yetmediği yerler (resim dosyaları) için. */
export const useLightTheme = () => useSyncExternalStore(subscribeTheme, () => root().getAttribute("data-theme") === "light", () => false);

/** Durum çubuğu: yeşil çalışıyor, sarı bekliyor, kırmızı sorunlu, gri kapalı, mavi bilgi. `busy` iş sürerken solup yanar. */
export function Mark({ state = "off", busy = false, label, className = "" }) {
  return <span className={`mark ${className}`} data-state={state} data-busy={busy || undefined} role={label ? "img" : undefined} aria-label={label} title={label} aria-hidden={label ? undefined : true} />;
}

/** Zeminsiz logo: harf temanın yazı rengini alır. Zeminli hâli assets/minus-logo.svg. */
export function MinusLogo({ size = 28, className = "" }) {
  return (
    <svg
      viewBox="32 32 192 192"
      width={size}
      height={size}
      role="img"
      aria-label="Minus"
      className={`shrink-0 select-none block text-[var(--text-primary)] ${className}`}
    >
      <path
        d="M40 36L116 83.5L116 124L76 99L76 124L40 124ZM40 164L76 164L76 197.5L40 220ZM216 36L140 83.5L140 124L180 99L180 124L216 124ZM216 164L180 164L180 197.5L216 220Z"
        fill="currentColor"
      />
      <path d="M40 132H216V156H40Z" fill="#00df9e" />
    </svg>
  );
}

export function StatusDot({ state = "off", pulse = false, className = "" }) {
  const bgMap = {
    on: "var(--success)",
    accent: "var(--accent)",
    warn: "var(--warning)",
    info: "var(--info)",
    err: "var(--danger)",
    off: "var(--text-muted)",
  };
  const glowMap = {
    on: "0 0 0 3px var(--success-soft)",
    accent: "0 0 0 3px var(--accent-soft)",
    warn: "0 0 0 3px var(--warning-soft)",
    err: "0 0 0 3px var(--danger-soft)",
  };
  return (
    <span
      style={{
        backgroundColor: bgMap[state] || bgMap.off,
        boxShadow: glowMap[state] || undefined,
      }}
      className={`inline-block w-2 h-2 rounded-full shrink-0 ${pulse ? "animate-pulse" : ""} ${className}`}
    />
  );
}

export function Badge({ children, tone = "neutral", className = "" }) {
  const styles = {
    neutral: {
      background: "rgba(255, 255, 255, 0.06)",
      color: "var(--text-secondary)",
      borderColor: "var(--border)",
    },
    accent: {
      background: "var(--accent-soft)",
      color: "var(--accent-text)",
      borderColor: "var(--accent-border)",
    },
    success: {
      background: "var(--success-soft)",
      color: "var(--success-text)",
      borderColor: "var(--success-border)",
    },
    info: {
      background: "var(--info-soft)",
      color: "var(--info-text)",
      borderColor: "var(--info-border)",
    },
    warn: {
      background: "var(--warning-soft)",
      color: "var(--warning-text)",
      borderColor: "var(--warning-border)",
    },
    danger: {
      background: "var(--danger-soft)",
      color: "var(--danger-text)",
      borderColor: "var(--danger-border)",
    },
  };
  return (
    <span
      style={{
        ...(styles[tone] || styles.neutral),
        boxShadow: "inset 0 1px 0 rgba(255, 255, 255, 0.08)",
      }}
      className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md border text-[11px] font-medium whitespace-nowrap ${className}`}
    >
      {children}
    </span>
  );
}

export function Button({
  children,
  variant = "secondary",
  size = "sm",
  className = "",
  style,
  disabled,
  type = "button",
  ...props
}) {
  const variantClasses = {
    primary: "glass-btn-primary",
    secondary: "glass-btn text-[var(--text-primary)]",
    accentSoft: "glass-btn-accent",
    ghost: "border border-transparent bg-transparent text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
    danger: "border",
    successSoft: "border",
  };
  const variantStyles = {
    danger: {
      background: "var(--danger-soft)",
      color: "var(--danger-text)",
      borderColor: "var(--danger-border)",
      boxShadow: "inset 0 1px 0 rgba(255, 255, 255, 0.08)",
    },
    successSoft: {
      background: "var(--success-soft)",
      color: "var(--success-text)",
      borderColor: "var(--success-border)",
      boxShadow: "inset 0 1px 0 rgba(255, 255, 255, 0.08)",
    },
  };
  const sizes = {
    xs: "h-7 px-2.5 text-[11px] rounded-lg gap-1",
    sm: "h-8 px-3 text-xs rounded-lg gap-1.5",
    md: "h-9 px-3.5 text-[13px] rounded-xl gap-2",
  };
  return (
    <motion.button
      whileHover={disabled ? undefined : { y: -0.5 }}
      whileTap={disabled ? undefined : { scale: 0.96 }}
      transition={SPRING_SNAPPY}
      type={type}
      disabled={disabled}
      {...props}
      style={{ ...variantStyles[variant], ...style }}
      className={`inline-flex items-center justify-center font-medium transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed whitespace-nowrap ${
        variantClasses[variant] || variantClasses.secondary
      } ${sizes[size] || sizes.sm} ${className}`}
    >
      {children}
    </motion.button>
  );
}

export function Panel({ children, className = "" }) {
  return (
    <motion.div
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
      className={`surface-card rounded-xl ${className}`}
    >
      {children}
    </motion.div>
  );
}

export function FieldLabel({ children, right }) {
  return (
    <div className="flex items-center justify-between gap-2 mb-1.5">
      <label className="text-[11.5px] font-medium text-[var(--text-secondary)]">
        {children}
      </label>
      {right ? (
        <span className="text-[11px] font-mono tabular text-[var(--accent-text)]">
          {right}
        </span>
      ) : null}
    </div>
  );
}

export function SegmentedControl({ options, value, onChange, className = "" }) {
  return (
    <div
      className={`inline-flex max-w-full flex-wrap items-center gap-0.5 p-0.5 rounded-xl bg-[var(--bg-sidebar)] border border-[var(--border)] ${className}`}
    >
      {options.map((opt) => {
        const active = value === opt.value;
        return (
          <button
            key={opt.value}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(opt.value)}
            className={`inline-flex items-center gap-1.5 h-7 px-3 rounded-[9px] text-[12.5px] font-medium cursor-pointer whitespace-nowrap ${
              active
                ? "bg-[var(--bg-active)] text-[var(--text-primary)]"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            {opt.icon ? <opt.icon className="w-3.5 h-3.5 shrink-0" /> : null}
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}
