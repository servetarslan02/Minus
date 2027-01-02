import { readStored } from "../../utils/app/storage.js";
import React, { useEffect, useState } from "react";
import LocalFile from "./LocalFile.jsx";
import { basenameOf } from "../../utils/files/media.js";

/** Yan panelin tarayıcısında tek dosyayı tam boy açan sayfa (`/?media_viewer=yol`). */
export default function MediaViewerPage({ rawPath }) {
  const path = String(rawPath || "").trim();
  const [theme] = useState(() => {
    return readStored("minus-theme") === "light" ? "light" : "dark";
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
