import React, { useCallback, useEffect, useState } from "react";
import { Plus } from 'lucide-react';
import { api } from "../../../api.js";
import { Button } from "../../common/ui.jsx";
import { PageActions, Tag } from '../common/StudioPrimitives.jsx';
import { ProviderList } from '../cloud/ProviderList.jsx';
import { CustomProviderForm } from '../cloud/CustomProviderForm.jsx';
import { useAddProvider } from '../cloud/useAddProvider.js';
import { useProviderSwitching } from '../cloud/useProviderSwitching.js';
import { useProviderSaving } from '../cloud/useProviderSaving.js';

export function isSafeHttpUrl(raw) {
  try {
    const u = new URL(String(raw || "").trim());
    return u.protocol === "http:" || u.protocol === "https:";
  } catch {
    return false;
  }
}

export const BUILT_IN = ["gemini", "openai", "anthropic", "cloudflare"];

export default function CloudPage({ onActivated, toast }) {
  const [providers, setProviders] = useState([]);
  const [activeId, setActiveId] = useState("local");
  const [edits, setEdits] = useState({});
  const [busyMap, setBusyMap] = useState({});
  const setBusyKey = (k, val) => setBusyMap((prev) => ({ ...prev, [k]: val }));
  const [testResult, setTestResult] = useState({});
  const [openId, setOpenId] = useState("");
  const [customOpen, setCustomOpen] = useState(false);
  const [customForm, setCustomForm] = useState({
    id: "",
    name: "",
    base_url: "",
    model: "",
    api_key: "",
  });

  const [loadError, setLoadError] = useState("");
  const loadProviders = useCallback(async () => {
    try {
      const d = await api("/api/cloud/providers");
      if (d?.ok && Array.isArray(d.providers)) {
        setProviders(d.providers);
        setActiveId(d.active_id || "local");
        setLoadError("");
      } else setLoadError(d?.error || "Sunucu yanıt vermedi.");
    } catch (e) {
      setLoadError(e.message);
    }
  }, []);

  useEffect(() => {
    loadProviders();
  }, [loadProviders]);

  const { getField, setField, testProvider, saveProvider } = useProviderSaving({ edits, setEdits, busyMap, toast, setBusyKey, setProviders, setActiveId, setTestResult });

  const { activateProvider, deleteProvider } = useProviderSwitching({ busyMap, setBusyKey, setProviders, setActiveId, onActivated, toast });

  const { addCustom } = useAddProvider({ customForm, toast, busyMap, setBusyKey, setProviders, setCustomForm, setCustomOpen });

  const active = providers.find((p) => p.id === activeId);

  return (
    <>
      <PageActions>
        <Button size="md" variant="secondary" aria-expanded={customOpen} onClick={() => setCustomOpen((v) => !v)}><Plus className="w-4 h-4" /> Başka sağlayıcı</Button>
      </PageActions>

      <div className="st-engine">
        <div>
          <Tag tone={active ? "on" : "off"}>{active ? "Bulut kullanılıyor" : "Yerel model kullanılıyor"}</Tag>
          <strong>{active ? `${active.name}, ${active.model || "model seçilmedi"}` : "Yanıtlar bilgisayarındaki modelden geliyor"}</strong>
          <small>{active ? "Yazdıkların bu sağlayıcıya gönderilir." : "Bir sağlayıcıda “Kullan”a basınca sohbet buluta geçer."}</small>
        </div>
        {active && <Button size="md" variant="primary" disabled={Boolean(busyMap["act:local"])} onClick={() => activateProvider("local")}>Yerel modele dön</Button>}
      </div>

      {customOpen && (
        <CustomProviderForm
          customForm={customForm}
          setCustomForm={setCustomForm}
          setCustomOpen={setCustomOpen}
          busyMap={busyMap}
          addCustom={addCustom}
        />
      )}

      {loadError && (
        <div role="alert" className="st-note is-bad flex flex-wrap items-center justify-between gap-3">
          <span>Bulut bağlantıları okunamadı: {loadError}</span>
          <Button size="sm" variant="secondary" onClick={loadProviders}>Yeniden dene</Button>
        </div>
      )}

      <ProviderList
        {...{
          providers, activeId, testResult, edits, openId, setOpenId, busyMap, activateProvider, getField,
          setField, deleteProvider, testProvider, saveProvider,
        }}
      />
    </>
  );
}
