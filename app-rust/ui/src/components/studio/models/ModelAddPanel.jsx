import React, { useEffect, useEffectEvent, useState } from "react";
import { FolderOpen, X } from "lucide-react";
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import { PillGroup } from "../common/SettingControls.jsx";
import { Field, IconButton, Row, Section, Tag } from "../common/StudioPrimitives.jsx";
import PathInput from "../common/PathInput.jsx";
import { FILE_ROWS, fmtBytes, roleLabel } from "../../../utils/files/modelFiles.js";
import { pickPath } from "../../../utils/files/pickPath.js";

const FAMILIES = [
  ["", "Otomatik"], ["qwen4-35b-a3b", "Qwen4-35B-A3B"], ["glimmer", "Glimmer 1.5 30B"], ["qwen", "Qwen3.8-Flash-Next"], ["swift", "Swift 1.5"],
  ["nemochonk", "Nemochonk 95B"], ["ling-3.2-air", "Ling-3.2-Air"], ["inkling-2-mini", "Inkling-2-Mini"], ["hy4-flash", "HY4-Flash"],
];
const VISION = [["", "Otomatik"], ["yes", "Açık"], ["cpu", "İşlemcide"], ["gpu", "Ekran kartında"], ["no", "Kapalı"]].map(([value, label]) => ({ value, label }));
const ROWS = FILE_ROWS.filter((r) => r.key !== "loop");

/** Klasörü tarar, model dosyalarını tanır ve Strata profili oluşturur. */
export default function ModelAddPanel({ startPath = "", port, toast, onClose, onAdded }) {
  const [path, setPath] = useState(startPath);
  const [busy, setBusy] = useState("");
  const [scan, setScan] = useState(null);
  const [error, setError] = useState("");
  const [manual, setManual] = useState(false);
  const [form, setForm] = useState({ family: "", model: "", custom_label: "", vision: "", shard1: "", shard2: "", mmproj: "", mtp: "" });
  const set = (patch) => setForm((f) => ({ ...f, ...patch }));

  const runScan = async (target = path) => {
    const p = String(target).trim();
    if (!p) return toast?.("Model klasörünü ya da dosyasını göster.", "err");
    setPath(p);
    setBusy("scan");
    setError("");
    setScan(null);
    try {
      const res = await api("/api/strata/scan", { method: "POST", timeoutMs: 0, body: JSON.stringify({ path: p }) });
      if (!res?.ok) return setError(res?.error || "Klasör taranamadı.");
      const found = res.scan || {};
      const files = Array.isArray(found.files) ? found.files : [];
      const of = (...roles) => files.find((f) => roles.includes(String(f.role || "").toLowerCase()))?.path || "";
      const first = found.builds?.[0];
      setScan(found);
      setForm((f) => ({ ...f, family: first?.family || f.family, model: first?.model || f.model, shard1: of("shard1", "model"), shard2: of("shard2", "ple"), mmproj: of("mmproj", "vision"), mtp: of("mtp") }));
    } catch (e) {
      setError(e?.message || "Klasör taranamadı.");
    } finally {
      setBusy("");
    }
  };
  const first = useEffectEvent(() => startPath && runScan(startPath));
  useEffect(() => {
    first();
  }, []);

  const adopt = async () => {
    setBusy("adopt");
    try {
      const payload = { path: path.trim(), port: Number(port || 18500) };
      for (const k of ["family", "model", "custom_label", "vision"]) if (form[k].trim()) payload[k] = form[k].trim();
      if (manual) {
        const roles = Object.fromEntries(ROWS.map((r) => [r.key, form[r.key].trim()]).filter(([, v]) => v));
        if (Object.keys(roles).length) payload.file_roles = roles;
      }
      const res = await api("/api/strata/adopt", { method: "POST", timeoutMs: 0, body: JSON.stringify(payload) });
      if (!res?.ok) return toast?.(res?.error || "Model eklenemedi.", "err");
      toast?.("Model eklendi, kullanıma hazır.");
      onClose();
      await onAdded?.();
    } catch (e) {
      toast?.(e?.message || "Model eklenemedi.", "err");
    } finally {
      setBusy("");
    }
  };

  const choose = async () => {
    const p = await pickPath("folder", "Model klasörünü seç", path, toast);
    if (p) runScan(p);
  };

  return (
    <Section title="Model ekle" desc="Klasörü seç; Minus içindeki model dosyalarını tanır. Dosyalar kopyalanmaz, yerinde kalır." data-setting="model-add" right={<IconButton icon={X} label="Model eklemeyi kapat" onClick={onClose} />}>
      <div className="flex flex-wrap gap-2">
        <input className="ui-input flex-1 min-w-[200px]" value={path} onChange={(e) => setPath(e.target.value)} onKeyDown={(e) => e.key === "Enter" && runScan()} placeholder="Klasör ya da .gguf / .strata dosyası" aria-label="Model yolu" />
        <Button size="md" variant="secondary" onClick={choose}><FolderOpen className="w-4 h-4" /> Klasör seç</Button>
        <Button size="md" variant="secondary" disabled={Boolean(busy) || !path.trim()} onClick={() => runScan()}>{busy === "scan" ? "Taranıyor…" : "Tara"}</Button>
      </div>
      {error && <p className="st-note is-bad mt-3">{error}</p>}
      {scan && (
        <div className="st-list mt-4">
          {(scan.builds || []).map((b, i) => (
            <Row key={`${b.family}-${b.model}-${i}`} title={`${b.family} ${b.model}`} desc={b.missing?.length ? `Eksik: ${b.missing.join(", ")}` : undefined} right={<Tag tone={b.can_start ? "on" : "warn"}>{b.can_start ? "Başlatılabilir" : "Eksik dosya"}</Tag>} />
          ))}
          {(scan.files || []).map((f, i) => (
            <Row key={`${f.path}-${i}`} title={<span title={f.path}>{f.name}</span>} meta={[roleLabel(f.role), f.family, fmtBytes(f.bytes)].filter(Boolean).join(",  ")} />
          ))}
        </div>
      )}
      <div className="st-list mt-4">
        <div className="st-set">
          <div><strong>Görsel okuma</strong><p>Model resimleri de anlasın. Otomatikte, görsel dosyası varsa açılır.</p></div>
          <div><PillGroup value={form.vision} onChange={(vision) => set({ vision })} options={VISION} label="Görsel okuma" /></div>
        </div>
      </div>
      {manual && (
        <div className="st-form mt-3">
          <Field label="Model ailesi">
            <select className="ui-input" value={form.family} onChange={(e) => set({ family: e.target.value })}>
              {FAMILIES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
            </select>
          </Field>
          <Field label="Yapı">
            <input className="ui-input" value={form.model} onChange={(e) => set({ model: e.target.value })} placeholder="IQ3_XXS, Q4_K_XL" />
          </Field>
          <Field label="Görünen ad" className="is-full">
            <input className="ui-input" value={form.custom_label} onChange={(e) => set({ custom_label: e.target.value })} placeholder="İstersen kendi adını ver" />
          </Field>
          {ROWS.map((r) => (
            <Field key={r.key} label={r.label}>
              <PathInput value={form[r.key]} onChange={(v) => set({ [r.key]: v })} placeholder={r.ph} title={r.label} near={path} toast={toast} />
            </Field>
          ))}
        </div>
      )}
      <div className="flex flex-wrap items-center justify-between gap-3 mt-4">
        <button type="button" className="st-link" onClick={() => setManual((v) => !v)}>{manual ? "Elle seçimi gizle" : "Dosyaları ve adı elle seç"}</button>
        <Button size="md" variant="primary" disabled={Boolean(busy) || !path.trim()} onClick={adopt}>{busy === "adopt" ? "Ekleniyor…" : "Modeli ekle"}</Button>
      </div>
    </Section>
  );
}
