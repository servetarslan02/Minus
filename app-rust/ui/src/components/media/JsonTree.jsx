import React, { useState } from "react";
import { ChevronRight } from "lucide-react";

const STEP = 100;
const kindOf = (v) => (v === null ? "null" : Array.isArray(v) ? "array" : typeof v);

function Node({ name, value, depth, open: startOpen }) {
  const kind = kindOf(value);
  const nested = kind === "object" || kind === "array";
  const [open, setOpen] = useState(startOpen);
  const [limit, setLimit] = useState(STEP);
  const label = name !== undefined && <span className="json-key">{name}</span>;
  if (!nested) {
    return (
      <div className="json-row" style={{ paddingLeft: depth * 16 + 26 }}>
        {label}
        <span data-type={kind}>{kind === "string" ? `"${value}"` : String(value)}</span>
      </div>
    );
  }
  const keys = kind === "array" ? value : Object.keys(value);
  const count = keys.length;
  return (
    <div role="group">
      <button type="button" className="json-row json-open" aria-expanded={open} style={{ paddingLeft: depth * 16 + 8 }} onClick={() => setOpen((o) => !o)} disabled={!count}>
        <ChevronRight className="w-3.5 h-3.5 shrink-0" style={{ transform: open && count ? "rotate(90deg)" : undefined, visibility: count ? undefined : "hidden" }} aria-hidden="true" />
        {label}
        <span className="json-count">{kind === "array" ? `${count} öğe` : count ? `${count} alan` : "boş"}</span>
      </button>
      {open && keys.slice(0, limit).map((k, i) => <Node key={kind === "array" ? i : k} name={kind === "array" ? i : k} value={kind === "array" ? k : value[k]} depth={depth + 1} open={depth < 1 && count <= 20} />)}
      {open && count > limit && (
        <button type="button" className="json-row json-open json-more" style={{ paddingLeft: depth * 16 + 42 }} onClick={() => setLimit((l) => l + STEP * 5)}>
          {(count - limit).toLocaleString("tr-TR")} öğe daha
        </button>
      )}
    </div>
  );
}

/** Açılıp kapanan JSON görünümü. Yalnız açık dallar çizilir. */
export default function JsonTree({ value, full = false }) {
  return (
    <div className="json-tree" style={full ? undefined : { maxHeight: 400 }} tabIndex={0} role="region" aria-label="JSON">
      <Node value={value} depth={0} open />
    </div>
  );
}
