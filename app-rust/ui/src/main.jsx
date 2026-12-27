import React from "react";
import { createRoot } from "react-dom/client";
import { MotionConfig } from "framer-motion";
import "./index.css";
import App from "./App.jsx";
import MediaViewerPage from "./components/MediaViewerPage.jsx";
import GlassTooltipLayer from "./components/GlassTooltipLayer.jsx";

const mediaViewerPath = new URLSearchParams(window.location.search).get("media_viewer");

createRoot(document.getElementById("root")).render(
  <React.StrictMode>
    <MotionConfig reducedMotion="user">
      {mediaViewerPath ? <MediaViewerPage rawPath={mediaViewerPath} /> : <App />}
      <GlassTooltipLayer />
    </MotionConfig>
  </React.StrictMode>
);
