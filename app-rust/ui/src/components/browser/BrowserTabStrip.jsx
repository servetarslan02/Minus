import { Maximize2, Minimize2, Plus, X } from "lucide-react";
import { PanelButton } from "../drawers/SidePanel.jsx";
import { TabIcon } from "./browserTabs.jsx";

// Tarayıcının sekme şeridi.
export default function BrowserTabStrip({ activeTabRef, closeTab, expanded, onClose, sendAction, shownTabs, toggleExpand }) {
  return (
    <header className="side-panel-head !gap-1 !pl-0">
      <div role="tablist" aria-label="Tarayıcı sekmeleri" className="browser-tabs">
        {shownTabs.map((t, i) => {
          const name = t.title || `Sekme ${i + 1}`;
          return (
            <div key={t.id} ref={t.active ? activeTabRef : null} className="browser-tab" data-active={t.active || undefined} title={t.url || name} onAuxClick={(e) => e.button === 1 && closeTab(t)}>
              <button type="button" role="tab" aria-selected={Boolean(t.active)} onClick={() => sendAction({ action: "switch_tab", id: t.id })}>
                <TabIcon tab={t} />
                <span className="truncate">{name}</span>
              </button>
              <PanelButton icon={X} label="Sekmeyi kapat (Ctrl+W)" className="browser-tab-close" iconClassName="!w-3 !h-3" onClick={() => closeTab(t)} />
            </div>
          );
        })}
      </div>
      <PanelButton icon={Plus} label="Yeni sekme (Ctrl+T)" onClick={() => sendAction({ action: "new_tab" })} />
      <span className="ml-auto flex items-center gap-0.5">
        <PanelButton icon={expanded ? Minimize2 : Maximize2} label={expanded ? "Paneli daralt" : "Paneli genişlet"} iconClassName="!w-3.5 !h-3.5" onClick={toggleExpand} />
        <PanelButton icon={X} label="Tarayıcıyı kapat" onClick={onClose} />
      </span>
    </header>
  );
}
