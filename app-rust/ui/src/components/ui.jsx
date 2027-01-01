/**
 * Ortak bileşenler. Her ekran aynı düğmeyi, etiketi ve durum çubuğunu buradan alır.
 * Renk, yarıçap ve gölge: styles/tokens.css. Düğme, alan, menü: styles/controls.css.
 * Pencere: Modal.jsx. Sağ panel, ikon düğmesi ve menü: SidePanel.jsx. Ayar satırı, anahtar, seçim: settings/kit.jsx.
 * Arayüz yazısı 12 pikselden küçük olmaz.
 */
import React, { useSyncExternalStore } from "react";

const root = () => document.documentElement;
const subscribeTheme = (notify) => {
  const obs = new MutationObserver(notify);
  obs.observe(root(), { attributes: true, attributeFilter: ["data-theme"] });
  return () => obs.disconnect();
};

/** Açık temada mıyız? CSS'in yetmediği yerler (resim dosyaları) için. */
export const useLightTheme = () => useSyncExternalStore(subscribeTheme, () => root().getAttribute("data-theme") === "light", () => false);

export function MinusLogo({ size = 28, className = "" }) {
  const light = useLightTheme();
  return <img src={light ? "/assets/minus-logo-light.png?v=6" : "/assets/minus-logo.png?v=6"} alt="Minus" draggable={false} style={{ width: size, height: size }} className={`block shrink-0 select-none object-contain ${className}`} />;
}

/** Minus çubuğu: yeşil çalışıyor, sarı bekliyor ya da kaydedilmedi, kırmızı sorunlu, gri kapalı, mavi okunuyor. `busy` iş sürerken solup yanar. */
export function Mark({ state = "off", busy = false, label, className = "" }) {
  return <span className={`mark ${className}`} data-state={state} data-busy={busy || undefined} role={label ? "img" : undefined} aria-label={label} title={label} aria-hidden={label ? undefined : true} />;
}

/** `tone`: neutral, accent, success, info, warn, danger. */
export function Badge({ children, tone = "neutral", className = "" }) {
  return <span className={`ui-badge ${className}`} data-tone={tone}>{children}</span>;
}

const VARIANTS = {
  primary: "glass-btn-primary",
  secondary: "glass-btn",
  accentSoft: "glass-btn-accent",
  ghost: "ui-btn-ghost",
  danger: "ui-btn-danger",
};

/** `variant`: primary (ekranın tek ana işi), secondary, accentSoft, ghost, danger. `size`: xs, sm, md. */
export function Button({ children, variant = "secondary", size = "sm", className = "", type = "button", ...props }) {
  return (
    <button type={type} {...props} data-size={size} className={`ui-btn ${VARIANTS[variant] || VARIANTS.secondary} ${className}`}>
      {children}
    </button>
  );
}
