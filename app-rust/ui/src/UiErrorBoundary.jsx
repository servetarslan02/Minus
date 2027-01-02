import React from "react";
import CrashCard from "./components/status/CrashCard.jsx";

/** Lazy modal/çekmece yükleme hatalarının tüm uygulamayı çökertmesini önleyen sınır. */
export class UiErrorBoundary extends React.Component {
  constructor(props) {
    super(props);
    this.state = { hasError: false, message: "" };
  }
  static getDerivedStateFromError(err) {
    return { hasError: true, message: err?.message || String(err || "Bilinmeyen hata") };
  }
  render() {
    if (this.state.hasError) {
      return (
        <CrashCard
          title="Pencere açılamadı"
          text="Sohbetin etkilenmedi. Kapatıp yeniden açmayı dene."
          detail={this.state.message}
          action="Kapat"
          onAction={() => {
            this.props.onRecover?.();
            this.setState({ hasError: false, message: "" });
          }}
        />
      );
    }
    return this.props.children;
  }
}
