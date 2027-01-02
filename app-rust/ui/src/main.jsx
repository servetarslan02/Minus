import React from "react";
import { createRoot } from "react-dom/client";
import { MotionConfig } from "framer-motion";
import "./index.css";
import App from "./App.jsx";
import MediaViewerPage from "./components/media/MediaViewerPage.jsx";
import CrashCard from "./components/status/CrashCard.jsx";
import GlassTooltipLayer from "./components/tooltip/GlassTooltipLayer.jsx";

class RootErrorBoundary extends React.Component {
  constructor(props) {
    super(props);
    this.state = { hasError: false, message: "" };
  }

  static getDerivedStateFromError(error) {
    return { hasError: true, message: error?.message || String(error || "Beklenmeyen arayüz hatası") };
  }

  componentDidCatch(error) {
    try {
      window.dispatchEvent(
        new CustomEvent("minus:live-error", {
          detail: { message: error?.message || String(error || "Render hatası"), source: "ErrorBoundary" },
        })
      );
    } catch {}
  }

  render() {
    if (this.state.hasError) {
      return (
        <CrashCard
          full
          title="Ekran çizilemedi"
          text="Sohbetlerin kayıtlı duruyor. Yenileyince kaldığın yerden sürer."
          detail={this.state.message}
          action="Yenile"
          onAction={() => window.location.reload()}
        />
      );
    }
    return this.props.children;
  }
}

if (typeof window !== "undefined" && !window.__minusGlobalErrorHooksInstalled) {
  window.__minusGlobalErrorHooksInstalled = true;
  window.addEventListener("error", (ev) => {
    // Tarayıcının "ölçüm bir sonraki kareye kaldı" bildirimidir, hata değildir.
    if (String(ev?.message).startsWith("ResizeObserver loop")) return;
    window.dispatchEvent(
      new CustomEvent("minus:live-error", {
        detail: { message: ev?.message || "Arayüz hatası", source: "window.error" },
      })
    );
  });
  window.addEventListener("unhandledrejection", (ev) => {
    const reason = ev?.reason;
    window.dispatchEvent(
      new CustomEvent("minus:live-error", {
        detail: { message: reason?.message || String(reason || "Bilinmeyen hata"), source: "unhandledrejection" },
      })
    );
  });
}

const mediaViewerPath = new URLSearchParams(window.location.search).get("media_viewer");
const rootEl = document.getElementById("root");
if (rootEl) {
  createRoot(rootEl).render(
    <React.StrictMode>
      <RootErrorBoundary>
        <MotionConfig reducedMotion="user">
          {mediaViewerPath ? <MediaViewerPage rawPath={mediaViewerPath} /> : <App />}
          <GlassTooltipLayer />
        </MotionConfig>
      </RootErrorBoundary>
    </React.StrictMode>
  );
} else {
  console.error("[minus-ui] #root öğesi bulunamadı; arayüz başlatılamadı.");
}
