import React, { useState } from "react";
import { FolderOpen } from "lucide-react";
import { IconButton } from "./StudioPrimitives.jsx";
import { pickPath } from "../../../utils/files/pickPath.js";

/** Yazılabilen dosya yolu ve Windows'un dosya seçme penceresi. */
export default function PathInput({ value, onChange, placeholder, title, near = "", mode = "file", toast }) {
  const [busy, setBusy] = useState(false);
  const pick = async () => {
    setBusy(true);
    const p = await pickPath(mode, `${title} seç`, value || near, toast);
    setBusy(false);
    if (p) onChange(p);
  };
  return (
    <span className="flex items-center gap-1">
      <input className="ui-input flex-1 min-w-0" value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} aria-label={title} title={value} />
      <IconButton icon={FolderOpen} label={`${title} seç`} disabled={busy} onClick={pick} />
    </span>
  );
}
