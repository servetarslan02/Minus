import React from "react";
import { createRoot } from "react-dom/client";
import { MotionConfig } from "framer-motion";
import "./index.css";
import App from "./App.jsx";
import MediaViewerPage from "./components/MediaViewerPage.jsx";
import GlassTooltipLayer from "./components/GlassTooltipLayer.jsx";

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
        <div className="min-h-screen bg-[#0c0d10] text-zinc-100 flex items-center justify-center p-6">
          <div className="max-w-md w-full rounded-2xl border border-zinc-800 bg-zinc-900/90 p-5 space-y-3">
            <h1 className="text-sm font-semibold text-red-400">Arayüz beklenmeyen bir hatayla karşılaştı</h1>
            <p className="text-xs font-mono text-zinc-400 break-words">{this.state.message}</p>
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="px-3 py-1.5 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-xs font-medium text-white cursor-pointer"
            >
              Arayüzü Yenile
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

if (typeof window !== "undefined" && !window.__minusGlobalErrorHooksInstalled) {
  window.__minusGlobalErrorHooksInstalled = true;
  window.addEventListener("error", (ev) => {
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
        detail: { message: reason?.message || String(reason || "Yakalanmamış söz reddi"), source: "unhandledrejection" },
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
