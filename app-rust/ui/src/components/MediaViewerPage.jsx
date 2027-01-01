import React, { useEffect, useState } from "react";
import LocalFile from "./media/LocalFile.jsx";
import { basenameOf } from "../utils/media.js";

/** Yan panelin tarayıcısında tek dosyayı tam boy açan sayfa (`/?media_viewer=yol`). */
export default function MediaViewerPage({ rawPath }) {
  const path = String(rawPath || "").trim();
  const [theme] = useState(() => {
    try {
      return localStorage.getItem("minus-theme") === "light" ? "light" : "dark";
    } catch {
      return "dark";
    }
  });
  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    document.title = basenameOf(path) || "Minus";
  }, [theme, path]);
  return (
    <main className="viewer-page">
      <LocalFile path={path} theme={theme} full />
    </main>
  );
}
