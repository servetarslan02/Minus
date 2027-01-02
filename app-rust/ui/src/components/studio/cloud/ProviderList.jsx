import { Section, Row, Tag, Field, IconButton } from '../common/StudioPrimitives.jsx';
import { Button } from '../../common/ui.jsx';
import { Trash2 } from 'lucide-react';
import { BUILT_IN } from '../system/CloudPage.jsx';

// Bulut sağlayıcılarının listesi.
export function ProviderList({
  providers, activeId, testResult, edits, openId, setOpenId, busyMap, activateProvider, getField,
  setField, deleteProvider, testProvider, saveProvider,
}) {
  return (
    <Section title="Sağlayıcılar">
      <div className="st-list">
        {providers.map((p) => {
          const isAct = activeId === p.id;
          const tr = testResult[p.id];
          const edited = Object.keys(edits[p.id] || {}).length > 0;
          const open = openId === p.id;
          const keyText = p.has_key ? `Anahtar ${p.api_key_masked || "kayıtlı"}${p.env_detected ? ", Windows ortamından" : ""}` : "Anahtar girilmedi";
          return (
            <Row
              key={p.id}
              title={<>{p.name}{isAct && <Tag tone="on">Kullanımda</Tag>}{edited && <Tag tone="warn">Kaydedilmedi</Tag>}</>}
              meta={[p.model, keyText].filter(Boolean).join(",  ")}
              right={
                <>
                  <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpenId(open ? "" : p.id)}>{open ? "Kapat" : p.has_key ? "Düzenle" : "Anahtar gir"}</Button>
                  {p.has_key && !isAct && <Button size="sm" variant="secondary" disabled={Boolean(busyMap[`act:${p.id}`])} onClick={() => activateProvider(p.id)}>Kullan</Button>}
                </>
              }
            >
              {open && (
                <div className="pt-4 pb-2">
                  <div className="st-form">
                    <Field label="Model"><input className="ui-input" value={getField(p, "model", p.model || "")} onChange={(e) => setField(p.id, "model", e.target.value)} placeholder="Model adı" /></Field>
                    <Field label="API anahtarı"><input className="ui-input" type="password" autoComplete="off" value={getField(p, "api_key", "")} onChange={(e) => setField(p.id, "api_key", e.target.value)} placeholder={p.has_key ? "Değiştirmek için yenisini yaz" : "Anahtarı yapıştır"} /></Field>
                    {p.provider === "cloudflare" && <Field label="Hesap kimliği (Account ID)"><input className="ui-input" value={getField(p, "account_id", "")} onChange={(e) => setField(p.id, "account_id", e.target.value)} placeholder={p.has_account_id ? p.account_id_masked : ""} /></Field>}
                    {p.max_tokens !== undefined && <Field label="En uzun yanıt (token)"><input className="ui-input" type="number" min="0" step="1024" value={getField(p, "max_tokens", p.max_tokens || "")} onChange={(e) => setField(p.id, "max_tokens", e.target.value)} placeholder="Sağlayıcı belirler" /></Field>}
                  </div>
                  {tr && <p className={`st-note mt-3 ${tr.ok ? "" : "is-bad"}`}>{tr.ok ? `${tr.model} ${tr.latency_ms} ms içinde yanıtladı: ${tr.reply}` : tr.error}</p>}
                  <div className="st-acts mt-4">
                    {(p.has_key || !BUILT_IN.includes(p.id)) && <IconButton danger icon={Trash2} label={BUILT_IN.includes(p.id) ? "Anahtarı sil" : "Sağlayıcıyı sil"} disabled={Boolean(busyMap[`del:${p.id}`])} onClick={() => deleteProvider(p.id)} />}
                    <span className="flex-1" />
                    <Button size="md" variant="secondary" disabled={Boolean(busyMap[`test:${p.id}`]) || !p.has_key} onClick={() => testProvider(p)}>{busyMap[`test:${p.id}`] ? "Deneniyor…" : "Bağlantıyı dene"}</Button>
                    <Button size="md" variant="primary" disabled={Boolean(busyMap[`save:${p.id}`]) || !edited} onClick={() => saveProvider(p)}>Kaydet</Button>
                  </div>
                </div>
              )}
            </Row>
          );
        })}
      </div>
    </Section>
  );
}
