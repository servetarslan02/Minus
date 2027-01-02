import { Section, Field } from '../common/StudioPrimitives.jsx';
import { Button } from '../../common/ui.jsx';

// OpenAI uyumlu başka bir sağlayıcı ekleme.
export function CustomProviderForm({ customForm, setCustomForm, setCustomOpen, busyMap, addCustom }) {
  return (
    <Section title="Başka sağlayıcı ekle" desc="OpenAI ile uyumlu her adres olur: OpenRouter, Groq, kendi sunucun.">
      <div className="st-form">
        <Field label="Kısa ad"><input className="ui-input" value={customForm.id} onChange={(e) => setCustomForm({ ...customForm, id: e.target.value })} placeholder="openrouter" /></Field>
        <Field label="Model"><input className="ui-input" value={customForm.model} onChange={(e) => setCustomForm({ ...customForm, model: e.target.value })} placeholder="Model adı" /></Field>
        <Field label="Adres"><input className="ui-input" value={customForm.base_url} onChange={(e) => setCustomForm({ ...customForm, base_url: e.target.value })} placeholder="https://openrouter.ai/api/v1" /></Field>
        <Field label="API anahtarı"><input className="ui-input" type="password" autoComplete="off" value={customForm.api_key} onChange={(e) => setCustomForm({ ...customForm, api_key: e.target.value })} /></Field>
      </div>
      <div className="st-acts mt-4 justify-end">
        <Button size="md" variant="ghost" onClick={() => setCustomOpen(false)}>Vazgeç</Button>
        <Button size="md" variant="primary" disabled={Boolean(busyMap.custom)} onClick={addCustom}>Ekle</Button>
      </div>
    </Section>
  );
}
