import React, { useCallback, useEffect, useRef, useState } from "react";
import { GitBranch, Trash2 } from "lucide-react";
import { api } from "../../../api.js";
import { confirmAction } from "../../../utils/app/confirmDialog.js";
import { Button } from "../../common/ui.jsx";
import { Checkbox, EmptyState, IconButton, Row, SearchInput } from "../common/StudioPrimitives.jsx";

// "2026-12-25T22:22:00.000Z" → "26 Ara 2026"; okunamayan değer olduğu gibi kalır
const gun = (v) => {
  const d = new Date(v);
  return v && !Number.isNaN(d.getTime()) ? d.toLocaleDateString("tr-TR", { day: "numeric", month: "short", year: "numeric" }) : v || "";
};
const EMPTY = { subject: "", predicate: "", object: "" };

/** Asistanın kişi, yer ve işler arasında kurduğu bağlar. */
export default function MemoryGraph({ toast }) {
  const [edges, setEdges] = useState(null);
  const [query, setQuery] = useState("");
  const [history, setHistory] = useState(false);
  const [form, setForm] = useState(EMPTY);
  const seqRef = useRef(0);

  const loadGraph = useCallback(async () => {
    const seq = ++seqRef.current;
    try {
      const r = await api(`/api/memory/graph?${new URLSearchParams({ q: query.trim(), include_history: history ? "1" : "0", limit: "80" })}`);
      if (seq === seqRef.current) setEdges(r.edges || []);
    } catch (err) {
      if (seq === seqRef.current) toast?.(`Bilgi grafı yüklenemedi: ${err.message}`, "err");
    }
  }, [query, history, toast]);
  useEffect(() => {
    const t = setTimeout(loadGraph, 150);
    return () => clearTimeout(t);
  }, [loadGraph]);

  const ready = Object.values(form).every((v) => v.trim());
  const addEdge = async (e) => {
    e.preventDefault();
    if (!ready) return;
    try {
      const r = await api("/api/memory/graph", { method: "POST", body: JSON.stringify(form) });
      if (!r.ok) return toast?.(r.error || "İlişki eklenemedi.", "err");
      toast?.(r.superseded > 0 ? `Eklendi; çelişen ${r.superseded} eski kayıt geçmişe alındı.` : "İlişki eklendi.");
      setForm(EMPTY);
      loadGraph();
    } catch (err) {
      toast?.(err.message, "err");
    }
  };
  const deleteEdge = async (ed) => {
    const ok = await confirmAction({ title: "İlişkiyi sil", description: `“${ed.subject}, ${ed.predicate}: ${ed.object}” silinecek.`, confirmText: "Sil", tone: "danger" });
    if (!ok) return;
    try {
      await api(`/api/memory/graph/${encodeURIComponent(ed.id)}`, { method: "DELETE" });
      loadGraph();
    } catch (err) {
      toast?.(err.message, "err");
    }
  };

  return (
    <>
      <form onSubmit={addEdge} className="flex flex-wrap gap-2">
        {[["subject", "Kim ya da ne (Minus)"], ["predicate", "İlişkisi (kullandığı motor)"], ["object", "Neyle (Strata)"]].map(([k, ph]) => (
          <input key={k} className="ui-input flex-1 min-w-[150px]" value={form[k]} onChange={(e) => setForm((f) => ({ ...f, [k]: e.target.value }))} placeholder={ph} aria-label={ph} />
        ))}
        <Button type="submit" size="md" variant="primary" disabled={!ready}>İlişki ekle</Button>
      </form>
      <div>
        <div className="flex flex-wrap items-center gap-4 mb-2">
          <SearchInput value={query} onChange={setQuery} placeholder="İlişkilerde ara" className="flex-1 basis-56" />
          <span className="inline-flex items-center gap-2 text-[13px] text-[var(--text-secondary)]"><Checkbox label="Eskiyenleri de göster" checked={history} onChange={setHistory} /> Eskiyenleri de göster</span>
        </div>
        {edges && !edges.length && <EmptyState icon={GitBranch} title={query ? "Eşleşen ilişki yok" : "Henüz ilişki yok"} desc={query ? undefined : "Yukarıdan ekleyebilirsin; sohbet ettikçe asistan da kendiliğinden ekler."} />}
        <div className="st-list">
          {(edges || []).map((ed) => (
            <Row
              key={ed.id}
              className={ed.status === "active" ? "" : "opacity-60"}
              title={<>{ed.subject}<span className="font-normal text-[var(--text-secondary)]">{ed.predicate}</span>{ed.object}</>}
              meta={[gun(ed.valid_from) + (ed.valid_until ? ` – ${gun(ed.valid_until)}` : ""), ed.status !== "active" && "artık geçerli değil", ed.hop === 2 && "dolaylı"].filter(Boolean).join(",  ")}
              right={<IconButton danger icon={Trash2} label="İlişkiyi sil" onClick={() => deleteEdge(ed)} />}
            />
          ))}
        </div>
      </div>
    </>
  );
}
