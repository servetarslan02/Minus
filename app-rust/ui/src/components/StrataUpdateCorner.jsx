import React from "react";
import { ChevronUp, Minus, X } from "lucide-react";
import { Mark } from "./ui.jsx";
import { PanelButton } from "./SidePanel.jsx";
import { StrataUpdateBody } from "./StrataUpdatePanel.jsx";
import { updateView } from "../utils/strataUpdate.js";

/**
 * Sağ alt köşedeki güncelleme kartı. Genel bakış açıksa onun altında durur ("side"), değilse mesaj kutusunun üstünde
 * ("dock"). İki yerde de yerleşimde kendi yerini alır; sohbeti, paneli ya da düğmeleri örtmez.
 */
export default function StrataUpdateCorner({ place = "dock", strata, modelUp, cloud, onStartModel }) {
  const shown = strata.wanted;
  const { mini } = strata;

  if (!shown) return null;
  const view = updateView(strata, { modelUp, cloud });
  const close = <PanelButton icon={X} label={view.id === "running" || view.id === "waiting" ? "Kapat, güncelleme sürer" : "Kapat"} iconClassName="!w-3.5 !h-3.5" onClick={strata.dismiss} />;
  return (
    <section aria-label="Strata güncellemesi" className="upd-corner" data-place={place} data-form={mini ? "mini" : "open"} data-state={view.id}>
      {mini ? (
        <div className="upd-mini">
          <button type="button" aria-expanded={false} title="Büyüt" onClick={() => strata.setMini(false)}>
            <Mark state={view.mark} busy={view.id === "running"} />
            <span role={view.id === "running" ? undefined : "status"}>{view.title}</span>
            <ChevronUp className="w-3.5 h-3.5" aria-hidden="true" />
          </button>
          {close}
          {view.percent > 0 && <i aria-hidden="true" style={{ transform: `scaleX(${view.percent / 100})` }} />}
        </div>
      ) : (
        <div className="upd-card">
          <header className="upd-head">
            <Mark state={view.mark} busy={view.id === "running"} />
            <h2>{view.title}</h2>
            <PanelButton icon={Minus} label="Küçült" iconClassName="!w-3.5 !h-3.5" aria-expanded onClick={() => strata.setMini(true)} />
            {close}
          </header>
          <StrataUpdateBody strata={strata} modelUp={modelUp} cloud={cloud} onStartModel={onStartModel} />
        </div>
      )}
    </section>
  );
}
