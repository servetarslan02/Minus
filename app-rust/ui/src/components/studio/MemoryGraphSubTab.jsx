import React from "react";
import { Trash2 } from "lucide-react";
import { Button } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { Empty, Field, Group, Notice, Row, Switch } from "../settings/kit.jsx";
import { SearchInput } from "./StudioPrimitives.jsx";

export default function MemoryGraphSubTab({ edges, newEdge, setNewEdge, addEdge, deleteEdge, graphQ, setGraphQ, lastExtract, graphMsg, autoExtract, onToggleAutoExtract, showHistory, onToggleHistory, onReload }) {
  const last = lastExtract?.status === "error" ? `Son deneme yapılamadı: ${lastExtract.reason}` : lastExtract?.status === "ok" ? `Son sohbetten ${lastExtract.memories_added} bilgi, ${lastExtract.edges_added} ilişki çıktı.` : "";
  return (
    <>
      <Group title="Öğrenme" note="Anında uygulanır">
        <Row id="memory-auto" title="Sohbetten kendiliğinden öğren" desc={`Kişisel bilgileri gizleyerek önemli bilgileri çıkarır. ${last}`}>
          <Switch label="Sohbetten kendiliğinden öğren" checked={autoExtract} onChange={onToggleAutoExtract} />
        </Row>
      </Group>
      {graphMsg && <Notice>{graphMsg}</Notice>}
      <Group
        title="İlişkiler"
        note={`${edges.length} ilişki`}
        actions={
          <>
            <SearchInput value={graphQ} onChange={setGraphQ} placeholder="İlişkilerde ara" className="w-52" />
            <Button onClick={onReload}>Yenile</Button>
          </>
        }
      >
        <form onSubmit={addEdge} className="set-form" data-setting="memory-graph">
          {[["subject", "Kim ya da ne", "Proje"], ["predicate", "İlişki", "motoru"], ["object", "Neye bağlı", "Unity"]].map(([key, label, ph]) => (
            <Field key={key} label={label} span={key === "predicate" ? 3 : key === "subject" ? 3 : 4}>
              <input value={newEdge[key]} onChange={(e) => setNewEdge((p) => ({ ...p, [key]: e.target.value }))} placeholder={ph} className="ui-input" />
            </Field>
          ))}
          <div data-span={2} className="flex justify-end">
            <Button type="submit" variant="primary" className="!h-[34px]">Ekle</Button>
          </div>
        </form>
        <Row title="Eski hâlleri de göster" desc="Değişen bilgiler silinmez, geçmişte kalır.">
          <Switch label="Eski hâlleri de göster" checked={showHistory} onChange={onToggleHistory} />
        </Row>
        {edges.length === 0 ? (
          <Empty title="Henüz ilişki yok" desc="Yukarıdan ekleyebilir ya da asistanın sohbetten öğrenmesini bekleyebilirsin." />
        ) : (
          <div className="set-items">
            {edges.map((ed) => {
              const current = ed.status === "active";
              return (
                <div key={ed.id} className="set-item py-2">
                  <div className={`min-w-0 flex-1 break-words leading-5 ${current ? "" : "opacity-60"}`}>
                    <strong className="font-medium">{ed.subject}</strong> <span className="text-[var(--accent-text)]">{ed.predicate}</span> {ed.object}
                    <span className="set-item-desc">
                      {[String(ed.valid_from || "").slice(0, 10), ed.valid_until && `${String(ed.valid_until).slice(0, 10)} tarihine kadar`, !current && "eski", ed.hop === 2 && "dolaylı"].filter(Boolean).join(", ")}
                    </span>
                  </div>
                  <PanelButton icon={Trash2} label="İlişkiyi sil" danger iconClassName="!w-3.5 !h-3.5" onClick={() => deleteEdge(ed.id)} />
                </div>
              );
            })}
          </div>
        )}
      </Group>
    </>
  );
}
