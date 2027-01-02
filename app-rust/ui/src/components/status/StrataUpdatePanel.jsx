import React from "react";
import { ArrowRight, Check, ChevronDown, ChevronRight, ExternalLink } from "lucide-react";
import { DropdownMenu } from "radix-ui";
import { Button, Mark } from "../common/ui.jsx";
import { formatBytes, formatEta, itemState, updateView } from "../../utils/engine/strataUpdate.js";

function Item({ item, job }) {
  const state = itemState(item, job);
  return (
    <li data-state={state.id}>
      <span className="upd-name">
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
    <section className="upd-news">
      <h3>Neler değişiyor?</h3>
      {notes.length > 0 && <ul lang={info.release_notes_lang || "en"}>{notes.map((line) => <li key={line}>{line}</li>)}</ul>}
      {link && <a href={link} target="_blank" rel="noopener noreferrer">{info.release_tag ? `${info.release_tag} notlarının tümü` : "Notların tümü"} (İngilizce) <ExternalLink className="w-3 h-3" aria-hidden="true" /></a>}
    </section>
  );
}

/** Düğmenin sağındaki küçük ok "Hemen güncelle" seçeneğini açar. */
function WithNow({ variant, onNow, onClick, children }) {
  return (
    <span className="ui-split">
      <Button variant={variant} onClick={onClick}>{children}</Button>
      <DropdownMenu.Root modal={false}>
        <DropdownMenu.Trigger asChild>
          <button type="button" className="ui-split-more" data-on={variant} aria-label="Güncelleme seçenekleri"><ChevronDown className="w-3.5 h-3.5" aria-hidden="true" /></button>
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content side="top" align="end" sideOffset={6} collisionPadding={8} className="panel-menu upd-now">
            <DropdownMenu.Item className="panel-menu-item" onSelect={onNow}>
              <span><b>Hemen güncelle</b><small>Süren yanıtı durdurur, beklemez</small></span>
            </DropdownMenu.Item>
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
    </span>
  );
}

/** Güncellemenin bütün hâlleri. Sohbetin köşesindeki kart da Ayarlar'daki motor penceresi de bunu gösterir. */
export function StrataUpdateBody({ strata, modelUp = false, cloud = false, onStartModel }) {
  const { info, job } = strata;
  const view = updateView(strata, { modelUp, cloud });
  const items = info?.items || [];
  return (
    <div className="upd" data-state={view.id}>
      <div className="upd-scroll">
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
      {view.id === "offer" && <Notes info={info} />}
      {items.length > 0 && view.id !== "done" && <ul className="upd-items">{items.map((item) => <Item key={item.component} item={item} job={job} />)}</ul>}
      {view.model && <p className="upd-model"><Mark state={view.model.state} busy={view.model.busy} /><span>{view.model.text}</span></p>}
      {view.id === "failed" && job.detail && (
        <details className="upd-fold">
          <summary><ChevronRight className="w-3.5 h-3.5 accordion-chevron" aria-hidden="true" />Ayrıntı</summary>
          <pre>{job.detail}</pre>
        </details>
      )}
      </div>
      {(view.action || view.canStop || view.modelDown) && (
        <div className="upd-actions">
          {view.canLater && <Button variant="ghost" onClick={strata.dismiss}>Sonra</Button>}
          {view.canStop && (view.id === "waiting" ? <WithNow variant="secondary" onClick={strata.cancel} onNow={strata.updateNow}>Vazgeç</WithNow> : <Button onClick={strata.cancel}>İndirmeyi durdur</Button>)}
          {view.modelDown && <Button onClick={onStartModel}>Modeli başlat</Button>}
          {view.action && <WithNow variant="primary" onClick={strata.update} onNow={strata.updateNow}>{view.action}</WithNow>}
        </div>
      )}
    </div>
  );
}
