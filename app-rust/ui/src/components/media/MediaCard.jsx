import React, { useContext } from "react";
import { Check, Copy, Download, FolderOpen, MoreHorizontal, PanelRight, RotateCw } from "lucide-react";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import { ChatSession, openInPanel, revealFile, useFlash } from "./files.js";
import { copyText, saveAs } from "../../utils/clipboard.js";
import { localMediaUrl } from "../../utils/media.js";

/** Sohbette gösterilen her içeriğin ortak çerçevesi: ad, kısa bilgi, sağda işlemler, altında içerik. */
export default function MediaCard({ icon: Icon, name, meta, actions, children, full = false, testId, className = "", ...rest }) {
  return (
    <section className={`media-card ${className}`} data-full={full || undefined} data-testid={testId} aria-label={name} {...rest}>
      <header className="media-head">
        {Icon && <Icon className="media-icon w-4 h-4" aria-hidden="true" />}
        <span className="media-name" title={name}>{name}</span>
        {meta && <span className="media-meta">{meta}</span>}
        <span className="media-actions">{actions}</span>
      </header>
      {children}
    </section>
  );
}

/** Kartın içini kaplayan durum: yükleniyor, boş ya da hata. Yüksekliği içerikle aynı tutulur ki sohbet zıplamasın. */
export function MediaState({ busy = false, title, detail, action, style }) {
  return (
    <div className="media-state" data-busy={busy || undefined} style={style} role={busy ? "status" : undefined}>
      {busy && <span className="mark" data-state="on" data-busy aria-hidden="true" />}
      <p>{title}</p>
      {detail && <p className="media-state-detail">{detail}</p>}
      {action}
    </div>
  );
}

export function MediaError({ error, retry, style, children }) {
  return (
    <MediaState
      style={style}
      title={error}
      action={
        <span className="flex gap-2">
          {retry && <button type="button" className="ui-btn glass-btn" data-size="xs" onClick={retry}><RotateCw className="w-3.5 h-3.5" aria-hidden="true" />Yeniden dene</button>}
          {children}
        </span>
      }
    />
  );
}

export function CopyButton({ text, label = "Kopyala", copy }) {
  const [done, flash] = useFlash();
  const run = async () => {
    try {
      const ok = copy ? await copy() : await copyText(text);
      flash(ok === false ? "no" : "ok");
    } catch {
      flash("no");
    }
  };
  const name = done === "ok" ? "Kopyalandı" : done === "no" ? "Kopyalanamadı" : label;
  return <PanelButton icon={done === "ok" ? Check : Copy} label={name} iconClassName={`!w-3.5 !h-3.5 ${done === "ok" ? "text-[var(--live-text)]" : ""}`} onClick={run} />;
}

/** Yerel dosyayla yapılabilecekler. `extra` görüntüleyicinin kendi satırlarıdır. */
export function FileMenu({ path, kind, file, name, full = false, extra = [] }) {
  const sid = useContext(ChatSession);
  const real = file?.info?.path || path;
  const [note, flash] = useFlash(2600);
  const items = [
    ...extra,
    !full && { id: "panel", label: "Yan panelde aç", icon: PanelRight, onSelect: () => openInPanel(real) },
    { id: "reveal", label: "Klasörde göster", icon: FolderOpen, onSelect: () => revealFile(real).catch((e) => flash(e.message)) },
    !["unknown", "json", "text"].includes(kind) && { id: "save", label: "Farklı kaydet", icon: Download, onSelect: () => saveAs(localMediaUrl(real, kind, { sid, download: true }), name) },
    { id: "path", label: "Yolu kopyala", icon: Copy, onSelect: () => copyText(real.replaceAll("/", "\\")) },
  ].filter((x) => x !== false);
  return (
    <>
      {note && <span className="text-[12px] text-[var(--danger-text)]" role="alert">{note}</span>}
      <PanelMenu label="Dosya işlemleri" icon={MoreHorizontal} items={items} />
    </>
  );
}
