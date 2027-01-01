import React, { useEffect, useEffectEvent, useState } from "react";
import { FolderOpen, X } from "lucide-react";
import { api } from "../../api.js";
import { Button } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { Choices, Field, Notice, Row } from "./kit.jsx";

const FAMILIES = [["", "Otomatik"], ["qwen4-35b-a3b", "Qwen4-35B-A3B"], ["glimmer", "Glimmer 1.5 30B"], ["qwen", "Qwen3.8-Flash-Next"], ["swift", "Swift 1.5"], ["nemochonk", "Nemochonk 95B"], ["ling-3.2-air", "Ling-3.2-Air"], ["inkling-2-mini", "Inkling-2-Mini"], ["hy4-flash", "HY4-Flash"]];
const VISION = [{ value: "", label: "Otomatik" }, { value: "yes", label: "Açık" }, { value: "cpu", label: "İşlemcide" }, { value: "gpu", label: "Ekran kartında" }, { value: "no", label: "Kapalı" }];
const ROLES = { model: "Ana model", shard1: "Ana model", shard2: "İkinci parça", ple: "İkinci parça (PLE)", mmproj: "Görsel", vision: "Görsel", mtp: "Hızlı yazım (MTP)", loop: "Loop" };
export const roleName = (role) => ROLES[String(role || "").toLowerCase()] || "Diğer";

const sizeText = (bytes) => {
  const gb = Number(bytes || 0) / 1024 ** 3;
  return !gb ? "" : gb >= 1 ? `${gb.toFixed(1)} GB` : `${Math.max(1, Math.round(gb * 1024))} MB`;
};

/** Windows'un dosya ya da klasör penceresini açar; vazgeçilirse boş döner. */
export async function pickPath(mode, title, from, toast) {
  try {
    const r = await api("/api/dialog/pick", { method: "POST", timeoutMs: 0, body: JSON.stringify({ mode, title, initial_dir: from || "" }) });
    if (!r?.ok) toast?.(r?.error || "Seçim penceresi açılamadı.", "err");
    return r?.ok && !r.cancelled ? r.path || "" : "";
  } catch (e) {
    toast?.(e?.message || "Seçim penceresi açılamadı.", "err");
    return "";
  }
}

export function PathField({ label, value, onChange, placeholder, from, span = 6, toast }) {
  return (
    <div className="set-field" data-span={span}>
      <span>{label}</span>
      <div className="flex gap-1.5">
        <input aria-label={label} value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} className="ui-input min-w-0 flex-1 font-mono !text-[12px]" />
        <Button aria-label={`${label}: dosya seç`} title="Dosya seç" className="!h-[34px] !px-2.5" onClick={async () => { const p = await pickPath("file", label, value || from, toast); if (p) onChange(p); }}>
          <FolderOpen className="w-3.5 h-3.5" />
        </Button>
      </div>
    </div>
  );
}

export default function AddModel({ startPath = "", port, toast, onClose, onAdded }) {
  const [path, setPath] = useState(startPath);
  const [form, setForm] = useState({ family: "", model: "", custom_label: "", vision: "", shard1: "", shard2: "", mmproj: "", mtp: "" });
  const [scan, setScan] = useState(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const [manual, setManual] = useState(false);
  const set = (key) => (value) => setForm((f) => ({ ...f, [key]: value }));

  const runScan = async (target) => {
    const where = String(target ?? path).trim();
    if (!where || busy) return;
    setPath(where);
    setBusy("scan");
    setError("");
    try {
      const r = await api("/api/strata/scan", { method: "POST", timeoutMs: 0, body: JSON.stringify({ path: where }) });
      if (!r?.ok) throw new Error(r?.error || "Klasör okunamadı.");
      const files = r.scan?.files || [];
      const build = r.scan?.builds?.[0];
      const find = (...roles) => files.find((f) => roles.includes(String(f.role || "").toLowerCase()))?.path || "";
      setScan(r.scan || {});
      setForm((f) => ({ ...f, family: build?.family || f.family, model: build?.model || f.model, shard1: find("shard1", "model"), shard2: find("shard2", "ple"), mmproj: find("mmproj", "vision"), mtp: find("mtp") }));
    } catch (e) {
      setScan(null);
      setError(e?.message || "Klasör okunamadı.");
    } finally {
      setBusy("");
    }
  };
  const firstScan = useEffectEvent(() => startPath && runScan(startPath));
  useEffect(() => {
    firstScan();
  }, []);

  const create = async () => {
    setBusy("create");
    setError("");
    try {
      const body = { path: path.trim(), port: Number(port) || 18500 };
      for (const k of ["family", "model", "custom_label", "vision"]) if (form[k].trim()) body[k] = form[k].trim();
      const roles = Object.fromEntries(["shard1", "shard2", "mmproj", "mtp"].filter((k) => form[k].trim()).map((k) => [k, form[k].trim()]));
      if (manual && Object.keys(roles).length) body.file_roles = roles;
      const r = await api("/api/strata/adopt", { method: "POST", timeoutMs: 0, body: JSON.stringify(body) });
      if (!r?.ok) throw new Error(r?.error || "Model eklenemedi.");
      toast?.("Model eklendi, başlatılabilir.");
      await onAdded();
    } catch (e) {
      setError(e?.message || "Model eklenemedi.");
      setBusy("");
    }
  };

  const builds = scan?.builds || [];
  return (
    <div className="flex flex-col gap-3 border-b border-[var(--border-subtle)] py-4">
      <div className="flex items-end gap-2">
        <div className="flex-1 min-w-0">
          <Field label="Model klasörü ya da dosyası">
            <input autoFocus value={path} onChange={(e) => setPath(e.target.value)} onKeyDown={(e) => e.key === "Enter" && runScan()} placeholder="D:\modeller\qwen4-35b-a3b" className="ui-input font-mono !text-[12.5px]" />
          </Field>
        </div>
        <Button className="!h-[34px]" onClick={async () => { const p = await pickPath("folder", "Model klasörünü seç", path, toast); if (p) runScan(p); }}>
          <FolderOpen className="w-3.5 h-3.5" /> Klasör seç
        </Button>
        <Button className="!h-[34px]" disabled={Boolean(busy) || !path.trim()} onClick={() => runScan()}>{busy === "scan" ? "Taranıyor" : "Tara"}</Button>
        <PanelButton icon={X} label="Model eklemeyi kapat" onClick={onClose} className="!h-[34px]" />
      </div>
      {error && <Notice tone="danger">{error}</Notice>}
      {builds.map((b) => (
        <Notice key={`${b.family}/${b.model}`} tone={b.can_start ? "info" : "warn"}>
          <strong className="font-medium text-[var(--text-primary)]">{b.family} {b.model}</strong>{" "}
          {b.can_start ? "başlatılabilir." : `için eksik dosya: ${(b.missing || []).join(", ")}`}
        </Notice>
      ))}
      {scan?.files?.length > 0 && (
        <div className="max-h-44 overflow-y-auto">
          {scan.files.map((f) => (
            <div key={f.path} className="flex items-baseline gap-3 py-1 text-[12.5px]">
              <span className="w-36 shrink-0 text-[var(--text-muted)]">{roleName(f.role)}</span>
              <span className="min-w-0 flex-1 truncate" title={f.path}>{f.name}</span>
              <span className="tabular text-[var(--text-muted)]">{sizeText(f.bytes)}</span>
            </div>
          ))}
        </div>
      )}
      <Row title="Görsel modülü" desc="Resim okuyan kısmın nerede çalışacağı.">
        <Choices label="Görsel modülü" value={form.vision} onChange={set("vision")} options={VISION} />
      </Row>
      {manual && (
        <div className="set-form">
          <Field label="Model ailesi" span={4}>
            <select value={form.family} onChange={(e) => set("family")(e.target.value)} className="ui-input">
              {FAMILIES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
            </select>
          </Field>
          <Field label="Sıkıştırma türü" span={4}>
            <input value={form.model} onChange={(e) => set("model")(e.target.value)} placeholder="Q4_K_XL" className="ui-input" />
          </Field>
          <Field label="Listede görünecek ad" span={4}>
            <input value={form.custom_label} onChange={(e) => set("custom_label")(e.target.value)} placeholder="İsteğe bağlı" className="ui-input" />
          </Field>
          {[["shard1", "Ana model dosyası"], ["shard2", "İkinci parça"], ["mmproj", "Görsel dosyası (mmproj)"], ["mtp", "Hızlı yazım dosyası (MTP)"]].map(([k, l]) => (
            <PathField key={k} label={l} value={form[k]} onChange={set(k)} from={path} placeholder={k === "shard1" ? "" : "Yoksa boş bırak"} toast={toast} />
          ))}
        </div>
      )}
      <div className="flex items-center justify-between gap-3">
        <Button variant="ghost" aria-expanded={manual} onClick={() => setManual((v) => !v)}>{manual ? "Dosyaları kendisi bulsun" : "Dosyaları elle seç"}</Button>
        <Button variant="primary" disabled={Boolean(busy) || !path.trim()} onClick={create}>{busy === "create" ? "Ekleniyor" : "Modeli ekle"}</Button>
      </div>
    </div>
  );
}
