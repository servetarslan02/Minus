import React from "react";
import { Archive, ArchiveRestore, Check, Copy, Trash2 } from "lucide-react";
import { PanelButton } from "../SidePanel.jsx";
import { Checkbox } from "./StudioPrimitives.jsx";

const tagsOf = (raw) => (Array.isArray(raw) ? raw.map(String) : String(raw || "").split(/[,;\s]+/)).map((s) => s.trim()).filter(Boolean).slice(0, 6);

const MemoryRow = React.memo(function MemoryRow({ m, checked, isCopied, onToggle, onCopy, onArchive, onDelete }) {
  const active = m.status === "active";
  const project = m.workspace ? String(m.workspace).split(/[\\/]/).filter(Boolean).pop() || m.workspace : "";
  return (
    <div className="set-item cv-row !items-start py-1.5" data-active={checked || undefined}>
      <span className="pt-0.5"><Checkbox checked={checked} label="Kaydı seç" onChange={(val) => onToggle(m.id, val)} /></span>
      <div className="min-w-0 flex-1">
        <p className="break-words text-[12.5px] leading-[18px]">{m.content}</p>
        <p className="set-item-desc">
          {m.category || "genel"}
          {project && <span title={m.workspace}>, {project}</span>}
          {typeof m.quality_score === "number" && <span data-testid="memory-quality-badge" title="Önem, güncellik ve kullanıma göre">, önem %{Math.round(Math.max(0, Math.min(1, m.quality_score)) * 100)}</span>}
          {tagsOf(m.keywords).map((t, i) => <span key={i}> #{t}</span>)}
        </p>
      </div>
      <span className="set-item-tail">
        <PanelButton icon={isCopied ? Check : Copy} label={isCopied ? "Kopyalandı" : "Kopyala"} iconClassName="!w-3.5 !h-3.5" onClick={() => onCopy(m.id, m.content)} />
        <PanelButton icon={active ? Archive : ArchiveRestore} label={active ? "Arşive kaldır" : "Arşivden geri al"} iconClassName="!w-3.5 !h-3.5" data-testid="memory-archive-btn" onClick={() => onArchive(m.id, active)} />
        <PanelButton icon={Trash2} label="Kaydı sil" danger iconClassName="!w-3.5 !h-3.5" onClick={() => onDelete(m.id)} />
      </span>
    </div>
  );
});

export default MemoryRow;
