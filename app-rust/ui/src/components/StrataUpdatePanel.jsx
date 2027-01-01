import React from "react";
import { ArrowRight, Check, ChevronRight, ExternalLink, X } from "lucide-react";
import { Button, Mark } from "./ui.jsx";
import { PanelButton } from "./SidePanel.jsx";
import { formatBytes, formatEta, itemState, updateView } from "../utils/strataUpdate.js";

function Item({ item, job }) {
  const state = itemState(item, job);
  return (
    <li data-state={state.id}>
      <span className="pop-text">
        {item.title}
        <small className="tabular">
          {item.installed ? <>{item.installed} <ArrowRight className="inline w-3 h-3" aria-label="yerine" /> {item.offered}</> : `${item.offered}, ilk kez yüklenecek`}
        </small>
      </span>
      <span className="upd-state">
        {state.id === "done" && <Check className="w-3.5 h-3.5" aria-hidden="true" />}
        {state.text || formatBytes(item.download_bytes)}
      </span>
    </li>
  );
}

function Notes({ info }) {
  const notes = info?.release_notes || [];
  const link = String(info?.release_url || "").startsWith("https://github.com/") ? info.release_url : "";
  if (!notes.length && !link) return null;
  return (
    <details className="upd-fold">
      <summary><ChevronRight className="w-3.5 h-3.5 accordion-chevron" aria-hidden="true" />Neler değişti?</summary>
      {notes.length > 0 && <ul lang="en">{notes.map((line) => <li key={line}>{line}</li>)}</ul>}
      {link && <a href={link} target="_blank" rel="noopener noreferrer">{info.release_tag ? `${info.release_tag} notlarının tümü` : "Notların tümü"} (İngilizce) <ExternalLink className="w-3 h-3" aria-hidden="true" /></a>}
    </details>
  );
}

/** Güncellemenin bütün hâlleri. Sohbetin köşesindeki kart da Ayarlar'daki motor penceresi de bunu gösterir. */
export function StrataUpdateBody({ strata, modelUp = false, cloud = false, onStartModel }) {
  const { info, job } = strata;
  const view = updateView(strata, { modelUp, cloud });
  const items = info?.items || [];
  return (
    <div className="upd" data-state={view.id}>
      <p className="upd-say" role={view.id === "failed" ? "alert" : "status"}>{view.text}</p>
      {view.id === "running" && (
        <div className="upd-run">
          <span className="upd-bar" role="progressbar" aria-label="Güncelleme" aria-valuemin={0} aria-valuemax={100} aria-valuenow={view.percent ?? undefined} data-unknown={view.percent === null || undefined}>
            <i style={view.percent === null ? undefined : { transform: `scaleX(${view.percent / 100})` }} />
          </span>
          <div className="tabular">
            <span>{view.step}</span>
            <span>{job.phase === "download" && job.total_bytes > 0 && [job.bytes_per_second > 0 && `${formatBytes(job.bytes_per_second)}/sn`, formatEta(job.eta_seconds)].filter(Boolean).join(", ")}</span>
          </div>
        </div>
      )}
      {items.length > 0 && view.id !== "done" && <ul className="upd-items">{items.map((item) => <Item key={item.component} item={item} job={job} />)}</ul>}
      {view.model && <p className="upd-model"><Mark state={view.model.state} busy={view.model.busy} /><span>{view.model.text}</span></p>}
      {view.id === "failed" && job.detail && (
        <details className="upd-fold">
          <summary><ChevronRight className="w-3.5 h-3.5 accordion-chevron" aria-hidden="true" />Ayrıntı</summary>
          <pre>{job.detail}</pre>
        </details>
      )}
      {view.id === "offer" && <Notes info={info} />}
      {(view.action || view.canStop || view.modelDown) && (
        <div className="upd-actions">
          {view.canLater && <Button variant="ghost" onClick={strata.dismiss}>Sonra</Button>}
          {view.canStop && <Button onClick={strata.cancel}>{view.id === "waiting" ? "Vazgeç" : "İndirmeyi durdur"}</Button>}
          {view.modelDown && <Button onClick={onStartModel}>Modeli başlat</Button>}
          {view.action && <Button variant="primary" onClick={strata.update}>{view.action}</Button>}
        </div>
      )}
    </div>
  );
}

/** Köşedeki kart. Kapatınca iş durmaz; aynı durum Ayarlar'da, Strata'nın penceresinde görünür. */
export default function StrataUpdatePanel({ strata, modelUp, cloud, onStartModel }) {
  const view = updateView(strata, { modelUp, cloud });
  return (
    <section aria-label="Strata güncellemesi">
      <header className="upd-head">
        <Mark state={view.mark} busy={view.id === "running"} />
        <h2>{view.title}</h2>
        <PanelButton icon={X} label={view.id === "running" ? "Gizle, güncelleme sürer" : "Kapat"} onClick={strata.dismiss} />
      </header>
      <StrataUpdateBody strata={strata} modelUp={modelUp} cloud={cloud} onStartModel={onStartModel} />
    </section>
  );
}
