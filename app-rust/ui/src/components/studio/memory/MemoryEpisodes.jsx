import React, { useCallback, useEffect, useState } from "react";
import { History } from "lucide-react";
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import { EmptyState, Nothing, PageActions, Row, Section, Tag } from "../common/StudioPrimitives.jsx";

/** Asistanın bitirdiği çok adımlı işler ve sohbet özetleri. */
export default function MemoryEpisodes({ episodes, toast, go }) {
  const [runs, setRuns] = useState(null);
  const [converting, setConverting] = useState(null);
  const load = useCallback(async () => {
    try {
      const r = await api("/api/memory/episodic?limit=60");
      setRuns(Array.isArray(r?.runs) ? r.runs : []);
    } catch (e) {
      setRuns([]);
      toast?.(e?.message || "Görev geçmişi yüklenemedi.", "err");
    }
  }, [toast]);
  useEffect(() => {
    load();
  }, [load]);

  const toSkill = async (id) => {
    if (converting != null) return;
    setConverting(id);
    try {
      const r = await api(`/api/memory/episodic/${encodeURIComponent(id)}/to-skill`, { method: "POST" });
      if (r?.ok) toast?.(`Beceri oluşturuldu: @${r.skill_name}`);
      else toast?.(r?.error || "Beceriye çevrilemedi.", "err");
    } catch (e) {
      toast?.(e?.message || "Beceriye çevrilemedi.", "err");
    } finally {
      setConverting(null);
    }
  };

  return (
    <div data-testid="memory-episodic-panel" className="flex flex-col gap-9">
      <PageActions><Button size="md" variant="secondary" onClick={() => go("skills")}>Becerileri aç</Button></PageActions>
      <Section title="Bitirdiği işler" count={runs?.length} desc="Birden çok araç kullanan başarılı işler kendiliğinden kaydedilir. Yine lazım olacaksa beceriye çevir.">
        {!runs ? <Nothing>Yükleniyor…</Nothing> : !runs.length ? (
          <EmptyState icon={History} title="Henüz kayıtlı iş yok" desc="En az iki araç kullanan ilk başarılı iş burada görünecek." />
        ) : (
          <div className="st-list">
            {runs.map((run) => (
              <Row
                key={run.id}
                title={run.goal}
                desc={run.lessons}
                meta={[run.tools_used?.length && `Araçlar: ${run.tools_used.join(", ")}`, run.workspace].filter(Boolean).join(".  ")}
                right={
                  <>
                    {run.outcome !== "success" && <Tag tone="warn">{run.outcome}</Tag>}
                    <Button size="sm" variant="secondary" data-testid="episodic-to-skill-btn" disabled={converting === run.id} onClick={() => toSkill(run.id)}>{converting === run.id ? "Çevriliyor…" : "Beceriye çevir"}</Button>
                  </>
                }
              />
            ))}
          </div>
        )}
      </Section>
      {episodes.length > 0 && (
        <Section title="Sohbet özetleri" count={episodes.length}>
          <div className="st-list">
            {episodes.map((ep) => (
              <details key={ep.id} data-testid="memory-episode" className="py-3">
                <summary className="cursor-pointer flex items-baseline justify-between gap-4">
                  <strong className="text-[14px] font-[550] min-w-0 truncate">{ep.title}</strong>
                  <small className="text-[12.5px] text-[var(--text-muted)] tabular shrink-0">{String(ep.created_at).slice(0, 10)}</small>
                </summary>
                <p className="mt-2 text-[var(--text-secondary)] whitespace-pre-wrap">{ep.summary}</p>
              </details>
            ))}
          </div>
        </Section>
      )}
    </div>
  );
}
