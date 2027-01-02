import React, { useEffect, useState } from "react";
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import { Field, Nothing, Row, Section } from "../common/StudioPrimitives.jsx";
import PathInput from "../common/PathInput.jsx";
import { FILE_ROWS, roleLabel } from "../../../utils/files/modelFiles.js";
import { enginePreview } from "../../../utils/engine/modelSettings.js";

const formOf = (profile) => {
  const f = profile?.files || {};
  return { shard1: f.model || f.shard1 || profile?.native_path || "", shard2: f.ple || f.shard2 || "", mmproj: f.mmproj || f.vision || "", mtp: f.mtp || "", loop: f.loop || "" };
};

/** Modelin dosya yolları, profilini silme ve motorun başlatma komutu. */
export default function ModelFiles({ model, profile, hasProfile, running, form, port, toast, onSaved }) {
  const [edit, setEdit] = useState(null);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState("");
  useEffect(() => {
    setEdit(null);
    setAsking(false);
  }, [model?.id, profile?.config_path]);

  const send = async (kind, url, body, done, failed) => {
    setBusy(kind);
    try {
      const res = await api(url, { method: "POST", timeoutMs: 0, body: JSON.stringify(body) });
      if (!res?.ok) return toast?.(res?.error || failed, "err");
      toast?.(done);
      setEdit(null);
      await onSaved?.();
    } catch (e) {
      toast?.(e?.message || failed, "err");
    } finally {
      setBusy("");
      setAsking(false);
    }
  };
  const files = Object.entries(profile?.files || {});

  return (
    <div className="flex flex-col gap-9">
      {hasProfile && (
        <Section
          data-setting="model-files"
          title="Model dosyaları"
          right={
            <>
              {!asking && <Button size="md" variant="secondary" onClick={() => setEdit((v) => (v ? null : formOf(profile)))}>{edit ? "Vazgeç" : "Yolları değiştir"}</Button>}
              {asking ? (
                <>
                  <Button size="md" variant="ghost" onClick={() => setAsking(false)}>Vazgeç</Button>
                  <Button size="md" variant="danger" disabled={Boolean(busy)} onClick={() => send("delete", "/api/strata/profile/delete", { config_path: profile.config_path }, "Profil silindi. Model dosyaların duruyor.", "Profil silinemedi.")}>{busy === "delete" ? "Siliniyor…" : "Evet, profili sil"}</Button>
                </>
              ) : (
                <Button size="md" variant="ghost" disabled={running} title={running ? "Önce motoru durdur" : "Yalnızca profili siler, model dosyalarına dokunmaz"} onClick={() => setAsking(true)}>Profili sil</Button>
              )}
            </>
          }
        >
          {edit ? (
            <>
              <div className="st-form">
                {FILE_ROWS.map((r) => (
                  <Field key={r.key} label={r.label} className={r.key === "loop" ? "is-full" : ""}>
                    <PathInput value={edit[r.key]} onChange={(v) => setEdit((e) => ({ ...e, [r.key]: v }))} placeholder={r.ph} title={r.label} near={model?.path} toast={toast} />
                  </Field>
                ))}
              </div>
              <Button size="md" variant="primary" className="self-end mt-4" disabled={Boolean(busy)} onClick={() => send("files", "/api/models/configure", { id: model.id, strata_config_path: profile.config_path, file_roles: edit }, "Dosya yolları kaydedildi.", "Dosya yolları kaydedilemedi.")}>{busy === "files" ? "Kaydediliyor…" : "Yolları kaydet"}</Button>
            </>
          ) : files.length ? (
            <div className="st-list">{files.map(([role, path]) => <Row key={role} title={roleLabel(role)} desc={String(path)} />)}</div>
          ) : (
            <Nothing>Ek dosya yolu yok.</Nothing>
          )}
        </Section>
      )}
      <Section data-setting="engine-command" title="Başlatma komutu" desc="Motor şu ayarlarla açılır.">
        <code className="st-code">{enginePreview(form, port, profile?.user_args || [])}</code>
      </Section>
    </div>
  );
}
