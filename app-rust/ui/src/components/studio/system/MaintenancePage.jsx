import React, { useEffect, useState } from "react";
import { api, apiOk } from "../../../api.js";
import { backupSize } from "../../../utils/files/backups.js";
import { confirmAction } from "../../../utils/app/confirmDialog.js";
import { Button } from "../../common/ui.jsx";
import { Nothing, Row, Section, StatRow, Tag } from "../common/StudioPrimitives.jsx";

const post = (url, body = {}) => apiOk(url, { method: "POST", timeoutMs: 0, body: JSON.stringify(body) });

/** Raporun satırları: "Ad: DURUM (yer)". Motorun kapalı olması hata değildir. */
function readReport(output) {
  return String(output || "").split("\n").filter((l) => l.includes(": ")).map((line) => {
    const at = line.indexOf(": ");
    const [, state = "", where = ""] = line.slice(at + 2).match(/^(VAR|YOK|AÇIK|KAPALI)(?: \((.*)\))?$/) || [];
    return { name: line.slice(0, at), state, detail: state ? where : line.slice(at + 2) };
  });
}
const STATES = { VAR: ["on", "Yerinde"], YOK: ["bad", "Bulunamadı"], "AÇIK": ["on", "Açık"], KAPALI: ["off", "Kapalı"] };

const scanRetention = async () => {
  const r = await post("/api/sessions/retention", { max_age_days: 15, dry_run: true });
  if (!r.sessions) return "15 günden eski sohbet yok.";
  const names = (r.targets || []).slice(0, 5).map((t) => t.title || "Adsız sohbet").join(", ");
  return `15 günden eski ${r.sessions} sohbet var${names ? `: ${names}${r.sessions > 5 ? " ve ötekiler" : ""}` : ""}. Hiçbiri silinmedi.`;
};

const JOBS = [
  {
    id: "clean", title: "Geçici dosyaları temizle", desc: "Geçici dosyaları ve tarayıcı önbelleğini siler, büyüyen kayıtları arşive ayırır.", button: "Temizle",
    run: async () => {
      const r = await post("/api/maintenance/auto-clean");
      return `${r.temp_files_removed} geçici dosya ve ${r.cdp_cache_mb_freed} MB tarayıcı önbelleği silindi, ${r.logs_archived} kayıt arşivlendi.`;
    },
  },
  {
    id: "images", title: "Eski görselleri temizle", desc: "Bir günden eski sohbetlerde kalan görselleri siler; yazılar durur.", button: "Temizle",
    ask: { title: "Eski görselleri temizle", description: "Bir günden eski sohbetlerdeki görseller silinecek. Yazışmalar durur.", confirmText: "Temizle", tone: "danger" },
    run: async () => {
      const r = await post("/api/sessions/clean-images");
      return r.images_removed ? `${r.images_removed} görsel silindi, ${backupSize(r.bytes_saved)} yer açıldı.` : "Silinecek eski görsel yok.";
    },
  },
  {
    id: "rotate", title: "Kayıtları arşivle", desc: "Büyüyen günlük dosyalarını arşive ayırır.", button: "Arşivle",
    run: async () => {
      const r = await post("/api/maintenance/rotate-logs");
      const n = Array.isArray(r.rotated) ? r.rotated.length : Number(r.rotated) || 0;
      return n ? `${n} kayıt dosyası arşive ayrıldı.` : "Arşivlenecek kadar büyüyen kayıt yok.";
    },
  },
  { id: "old", title: "Eski sohbetleri tara", desc: "15 günden eski sohbetleri sayar, hiçbirini silmez.", button: "Tara", run: scanRetention },
];

export default function MaintenancePage({ tick }) {
  const [report, setReport] = useState(null);
  const [cache, setCache] = useState(null);
  const [notes, setNotes] = useState({});
  const [busy, setBusy] = useState("");

  const loadCacheStats = async () => {
    try {
      setCache(await api("/api/tools/cache/stats"));
    } catch (e) {
      setNotes((n) => ({ ...n, cache: { bad: true, text: `Önbellek okunamadı: ${e?.message || "Ağ hatası"}` } }));
    }
  };
  useEffect(() => {
    let live = true;
    loadCacheStats();
    apiOk("/api/health-report")
      .then((r) => live && setReport(readReport(r.output)))
      .catch((e) => live && setNotes((n) => ({ ...n, health: { bad: true, text: `Sağlık kontrolü yapılamadı: ${e.message}` } })));
    return () => {
      live = false;
    };
  }, [tick]);

  const run = async (job) => {
    if (job.ask && !(await confirmAction(job.ask))) return;
    setBusy(job.id);
    try {
      const text = await job.run();
      setNotes((n) => ({ ...n, [job.id]: { text } }));
    } catch (e) {
      setNotes((n) => ({ ...n, [job.id]: { bad: true, text: `Olmadı: ${e.message}` } }));
    } finally {
      setBusy("");
    }
  };
  const clearToolCache = () =>
    run({
      id: "cache",
      ask: { title: "Araç önbelleğini temizle", description: "Saklanan araç sonuçları silinecek. Araçlar bir süre biraz daha yavaş yanıt verebilir.", confirmText: "Temizle", tone: "danger" },
      run: async () => {
        const r = await post("/api/tools/cache/clear");
        await loadCacheStats();
        return `${r.removed ?? 0} kayıt silindi.`;
      },
    });
  const note = (id) => notes[id] && <p role="status" className={`pb-3 text-[13px] ${notes[id].bad ? "text-[var(--danger-text)]" : "text-[var(--live-text)]"}`}>{notes[id].text}</p>;
  const missing = report?.filter((x) => x.state === "YOK").length;

  return (
    <>
      <Section title="Sağlık kontrolü" desc={report ? (missing ? `${missing} parça yerinde değil.` : "Bütün parçalar yerinde.") : "Denetleniyor…"}>
        {note("health")}
        <div className="st-facts">
          {(report || []).filter((x) => x.state).map((x) => {
            const [tone, text] = STATES[x.state];
            return <div key={x.name} title={x.detail}><span>{x.name}</span><Tag tone={tone}>{text}</Tag></div>;
          })}
        </div>
      </Section>
      <Section title="Yer aç">
        <div className="st-list">
          {JOBS.map((job) => (
            <div key={job.id}>
              <Row title={job.title} meta={job.desc} right={<Button size="md" variant="secondary" disabled={Boolean(busy)} onClick={() => run(job)}>{busy === job.id ? "Sürüyor…" : job.button}</Button>} />
              {note(job.id)}
            </div>
          ))}
        </div>
      </Section>
      <Section title="Araç önbelleği" desc="Aynı iş yeniden istenince araç baştan çalışmaz, sonucu buradan gelir." right={<Button size="md" variant="secondary" disabled={Boolean(busy) || !cache?.entries} onClick={clearToolCache}>Temizle</Button>}>
        {note("cache")}
        {cache ? <StatRow items={[["Saklanan sonuç", cache.entries ?? 0], ["Önbellekten verilen", cache.hits ?? 0], ["İsabet", `%${Math.round(cache.hit_rate_pct ?? 0)}`]]} /> : <Nothing>Okunuyor…</Nothing>}
      </Section>
    </>
  );
}
