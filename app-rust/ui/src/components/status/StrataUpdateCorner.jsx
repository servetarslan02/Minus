import React, { useState } from "react";
import { ChevronUp, Minus, X } from "lucide-react";
import { Mark } from "../common/ui.jsx";
import { PanelButton } from "../drawers/SidePanel.jsx";
import { StrataUpdateBody } from "./StrataUpdatePanel.jsx";
import { updateView } from "../../utils/engine/strataUpdate.js";

/**
 * Strata güncelleme kartı. Açıkken mesaj kutusunun sağındaki sütunda durur ("side"); küçükken ya da pencere darken mesaj
 * kutusunun yanında veya üstündedir ("dock"). Hiçbirinde sohbeti, paneli ya da düğmeleri örtmez.
 */
export default function StrataUpdateCorner({ place = "dock", tight = false, strata, modelUp, cloud, onStartModel }) {
  const shown = strata.wanted;
  const [grown, setGrown] = useState(false);
  // Sağda sütuna yer yoksa kart küçük başlar; açık hâli sohbetin üstünü kapatırdı.
  const mini = tight ? !grown : strata.mini;
  const setMini = (next) => (tight ? setGrown(!next) : strata.setMini(next));

  if (!shown) return null;
  const view = updateView(strata, { modelUp, cloud });
  const close = <PanelButton icon={X} label={view.id === "running" || view.id === "waiting" ? "Kapat, güncelleme sürer" : "Kapat"} iconClassName="!w-3.5 !h-3.5" onClick={strata.dismiss} />;
  return (
    <section aria-label="Strata güncellemesi" className="upd-corner" data-place={place} data-form={mini ? "mini" : "open"} data-state={view.id}>
      {mini ? (
        <div className="upd-mini">
          <button type="button" aria-expanded={false} title="Büyüt" onClick={() => setMini(false)}>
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
            <PanelButton icon={Minus} label="Küçült" iconClassName="!w-3.5 !h-3.5" aria-expanded onClick={() => setMini(true)} />
            {close}
          </header>
          <StrataUpdateBody strata={strata} modelUp={modelUp} cloud={cloud} onStartModel={onStartModel} />
        </div>
      )}
    </section>
  );
}
