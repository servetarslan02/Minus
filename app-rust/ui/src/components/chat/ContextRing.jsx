import React, { useEffect, useRef, useState } from "react";
import { Minimize2 } from "lucide-react";
import { fmtCtx } from "../../api.js";
import { computeContextRingState } from "../../utils/contextMath.js";
import Pop from "../Popover.jsx";
import { Button } from "../ui.jsx";

const tr = (n) => Number(n || 0).toLocaleString("tr-TR");
const share = (part, whole) => (whole > 0 ? (part / whole) * 100 : 0);

/** Sohbetin modelin belleğinde tuttuğu yer: düğmede yüzde, açılınca neyin ne kadar tuttuğu. */
export default function ContextRing({
  sessionId,
  streaming,
  slots,
  sessionCtx,
  maxCtx,
  cloudActive = false,
  messages = [],
  cachedTokens = 0,
  onCompact,
  compacting = false,
  canCompact = false,
}) {
  const [told, setTold] = useState(null);
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;
  useEffect(() => setTold(null), [sessionId]);

  const state = computeContextRingState({
    streaming,
    slots,
    sessionCtx,
    maxCtx,
    cloudActive,
    messages,
    cachedTokens,
  });
  if (state.activeLimit <= 0) return null;

  const {
    isStrataExact = false,
    strataCached = 0,
    strataReading = 0,
    strataAnswer = 0,
    activeLimit,

    tokSystem,
    tokUser,
    tokAssistant,
    tokThink,
    tokTool,
    totalUsed,
    pct,
    remaining,
    isDanger,
    isWarn,
    compacted = false,
  } = state;
  const parts = isStrataExact
    ? [
        ["Hazır duran", strataCached, "var(--ctx-1)"],
        ["Yeni okunan", strataReading, "var(--ctx-2)"],
        ["Yanıt", strataAnswer, "var(--ctx-3)"],
      ]
    : [
        [compacted ? "Özet, kurallar ve araçlar" : "Kurallar ve araçlar", tokSystem, "var(--ctx-4)"],
        ["Mesajların", tokUser, "var(--ctx-2)"],
        ["Yanıtlar", tokAssistant, "var(--ctx-1)"],
        ["Düşünme", tokThink, "var(--ctx-3)"],
        ["Araç çıktıları", tokTool, "var(--ctx-5)"],
      ];
  const bar = parts.filter(([, n]) => n > 0).map(([name, n, color]) => <i key={name} style={{ width: `${Math.max(1.5, share(n, activeLimit))}%`, background: color }} />);
  const level = isDanger ? "full" : isWarn ? "high" : undefined;

  const compact = async () => {
    const clicked = sessionId;
    const before = totalUsed;
    setTold(null);
    const res = await onCompact();
    if (sessionIdRef.current !== clicked || !res) return;
    if (!res.ok) setTold({ tone: "danger", text: res.error || "Sohbet özetlenemedi." });
    else if (res.compacted) setTold({ text: `${res.removed_items} mesaj özetlendi, ${fmtCtx(before)} yerine ${fmtCtx(Number(res.new_context_len || 0))} yer tutuyor.` });
    else setTold({ text: res.reason || "Özetlenecek kadar eski mesaj yok." });
  };

  return (
    <Pop
      label="Sohbet belleği"
      side="top"
      className="pop-context"
      trigger={
        <button type="button" className="dock-btn" title={`Sohbet belleği: ${tr(totalUsed)} / ${fmtCtx(activeLimit)}`} aria-label={`Sohbet belleği %${pct} dolu`}>
          <span className="ctx-bar hidden @lg:flex" aria-hidden="true">{bar}</span>
          <span className="tabular" data-level={level}>%{pct}</span>
        </button>
      }
    >
      <div className="ctx-head">
        <h3 className="pop-title">Sohbet belleği</h3>
        <strong className="tabular" data-level={level}>%{pct}</strong>
      </div>
      <span className="ctx-bar" aria-hidden="true">{bar}</span>
      <dl className="ctx-list">
        {[...parts, ["Boş", remaining, ""]].map(([name, n, color]) => (
          <div key={name} data-empty={n <= 0 || undefined}>
            <dt><i style={{ background: color || "var(--border-strong)" }} aria-hidden="true" />{name}</dt>
            <dd>{fmtCtx(Math.max(0, n)) || "0"}</dd>
            <dd>%{share(Math.max(0, n), activeLimit).toFixed(1).replace(".", ",")}</dd>
          </div>
        ))}
      </dl>
      {told && <p role="status" className="pop-note" data-tone={told.tone}>{told.text}</p>}
      {onCompact && (
        <Button variant={pct >= 75 ? "primary" : "secondary"} className="w-full" disabled={streaming || compacting || !canCompact} title="Eski mesajlar modele özet olarak gider, sohbetten silinmez" onClick={compact}>
          <Minimize2 className="w-3.5 h-3.5" aria-hidden="true" />
          {compacting ? "Özetleniyor" : "Eski mesajları özetle"}
        </Button>
      )}
    </Pop>
  );
}
