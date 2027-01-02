import React, { useEffect, useState } from "react";
import { FileClock } from "lucide-react";
import { apiOk } from "../../../api.js";
import { confirmAction } from "../../../utils/app/confirmDialog.js";
import { Button } from "../../common/ui.jsx";
import { EmptyState, Row, SearchInput } from "../common/StudioPrimitives.jsx";

const split = (path) => {
  const at = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return [path.slice(at + 1), path.slice(0, at)];
};

export default function FilesPage({ toast, tick }) {
  const [files, setFiles] = useState(null);
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState("");
  const loadFileHist = async () => {
    try {
      setFiles((await apiOk("/api/file-history")).items || []);
    } catch (e) {
      setFiles((old) => old || []);
      toast?.(`Dosya geçmişi yüklenemedi: ${e?.message || "Ağ hatası"}`, "err");
    }
  };
  useEffect(() => {
    loadFileHist();
  }, [tick]);

  const undoFile = async (path) => {
    const ok = await confirmAction({ title: "Dosyayı geri al", description: `“${path}” son işte değiştirilmeden önceki hâline dönecek.`, confirmText: "Geri al", tone: "danger" });
    if (!ok) return;
    setBusy(path);
    try {
      await apiOk("/api/undo/revert-files", { method: "POST", body: JSON.stringify({ paths: [path] }) });
      toast?.(`${split(path)[0]} geri alındı.`);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy("");
      loadFileHist();
    }
  };
  if (!files) return null;
  if (!files.length) return <EmptyState icon={FileClock} title="Henüz değişen dosya yok" desc="Asistan bir dosyayı değiştirmeden önce eski hâlini saklar; buradan tek tıkla geri alırsın." />;
  const shown = files.filter((f) => f.path.toLowerCase().includes(query.trim().toLowerCase()));
  return (
    <>
      {files.length > 8 && <SearchInput value={query} onChange={setQuery} placeholder="Dosya ara" />}
      <div className="st-list">
        {shown.map((f) => {
          const [name, folder] = split(f.path);
          return <Row key={f.path} title={name} desc={<span className="break-all">{folder}</span>} meta={`${f.count} eski hâli saklı`} right={<Button size="md" variant="secondary" disabled={Boolean(busy)} onClick={() => undoFile(f.path)}>{busy === f.path ? "Alınıyor…" : "Geri al"}</Button>} />;
        })}
      </div>
    </>
  );
}
