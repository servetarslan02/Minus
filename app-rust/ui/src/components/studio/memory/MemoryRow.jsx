import React from "react";
import { Archive, ArchiveRestore, Copy, Trash2 } from "lucide-react";
import { Checkbox, IconButton } from "../common/StudioPrimitives.jsx";

const words = (raw) => (Array.isArray(raw) ? raw.map(String) : String(raw || "").split(/[,;\s]+/)).map((s) => s.trim()).filter(Boolean).slice(0, 6);

const MemoryRow = React.memo(function MemoryRow({ m, checked, picking, onToggle, onCopy, onArchive, onDelete }) {
  const active = m.status === "active";
  const folder = m.workspace && (String(m.workspace).split(/[\\/]/).filter(Boolean).pop() || m.workspace);
  return (
    <div className={`st-row st-mem cv-row ${picking ? "is-picking" : ""}`}>
      <Checkbox label="Kaydı seç" checked={checked} onChange={(on) => onToggle(m.id, on)} />
      <div className="min-w-0 flex-1">
        <p>{m.content}</p>
        <small>
          <span>{m.category || "genel"}</span>
          {folder && <span title={m.workspace}>{folder} klasöründe</span>}
          {typeof m.quality_score === "number" && <span data-testid="memory-quality-badge" title="Önemi, güncelliği ve ne sıklıkla kullanıldığına göre">değeri %{Math.round(Math.max(0, Math.min(1, m.quality_score)) * 100)}</span>}
          {words(m.keywords).map((t, i) => <span key={i}>#{t}</span>)}
        </small>
      </div>
      <div className="st-row-tools">
        <IconButton icon={Copy} label="Kopyala" onClick={() => onCopy(m.content)} />
        <IconButton icon={active ? Archive : ArchiveRestore} label={active ? "Arşive kaldır" : "Arşivden geri al"} data-testid="memory-archive-btn" onClick={() => onArchive(m.id, active)} />
        <IconButton danger icon={Trash2} label="Kaydı sil" onClick={() => onDelete(m.id)} />
      </div>
    </div>
  );
});

export default MemoryRow;
