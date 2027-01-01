import React, { useCallback, useEffect, useState } from "react";
import { api } from "../../api.js";
import { Mark } from "../ui.jsx";
import { Module, Row, Switch } from "./kit.jsx";
import { setOffered } from "./sections.js";

/** Sunucuda tutulan iki ayar. Sunucu o ucu tanımıyorsa kartı da arama sonucu da çıkmaz. */
const KINDS = {
  "web-search": { url: "/api/web-search/config", field: "backup_enabled" },
  "self-review": { url: "/api/self-review/config", field: "enabled" },
};

export function useServerSwitches({ open, toast }) {
  const [state, setState] = useState({});
  const [saving, setSaving] = useState("");
  const load = useCallback(async () => {
    const rows = await Promise.all(Object.entries(KINDS).map(async ([id, { url, field }]) => {
      // Ucun yokluğu hata değildir: eski sunucuda bu ayar yoktur.
      const r = await api(url).catch(() => null);
      const known = typeof r?.[field] === "boolean";
      setOffered(id, known);
      return [id, known ? r : null];
    }));
    setState(Object.fromEntries(rows));
  }, []);
  useEffect(() => {
    if (open) load();
  }, [open, load]);
  const change = async (id, on) => {
    const { url, field } = KINDS[id];
    setSaving(id);
    try {
      const r = await api(url, { method: "POST", body: JSON.stringify({ [field]: on }) });
      if (typeof r?.[field] !== "boolean") throw new Error(r?.error || "sunucu yanıtı anlaşılmadı");
      setState((s) => ({ ...s, [id]: { ...s[id], ...r } }));
    } catch (e) {
      toast?.(`Ayar kaydedilemedi: ${e.message}`, "err");
    } finally {
      setSaving("");
    }
  };
  return { state, saving, change };
}

const waitText = (secs) => (secs >= 90 ? `${Math.round(secs / 60)} dk` : `${Math.max(1, Math.round(secs))} sn`);

export function WebSearchCard({ switches }) {
  const config = switches.state["web-search"];
  if (!config) return null;
  const on = config.backup_enabled;
  const sources = Array.isArray(config.sources) ? config.sources : [];
  const ready = sources.filter((s) => s.ready).length;
  return (
    <Module id="web-search" sub={`${on ? "Yedek kaynak açık" : "Yedek kaynak kapalı"}${sources.length ? `, ${ready === sources.length ? "kaynaklar hazır" : ready ? `${sources.length} kaynaktan ${ready} tanesi hazır` : "şu an hiçbir kaynak hazır değil"}` : ""}`}>
      <Row id="web-backup" title="Yedek kaynağı kullan" desc="DuckDuckGo yanıt veremezse aradığın söz Exa adlı ikinci bir siteye gönderilir. Kapalıyken arama yalnız DuckDuckGo'ya ve anahtarını girdiğin kaynaklara gider.">
        <Switch label="Yedek kaynağı kullan" checked={on} disabled={switches.saving === "web-search"} onChange={(v) => switches.change("web-search", v)} />
      </Row>
      {sources.length > 0 && (
        <ul className="set-sources" aria-label="Arama kaynakları">
          {sources.map((s) => (
            <li key={s.id || s.name}>
              <Mark state={s.ready ? "on" : "wait"} />
              <span>{s.name}</span>
              <small>{s.ready ? "Hazır" : [s.reason, Number(s.retry_secs) > 0 && `${waitText(Number(s.retry_secs))} sonra yeniden denenir`].filter(Boolean).join(", ") || "Hazır değil"}</small>
            </li>
          ))}
        </ul>
      )}
    </Module>
  );
}

export function SelfReviewCard({ switches }) {
  const config = switches.state["self-review"];
  if (!config) return null;
  return (
    <Module id="self-review" sub={config.enabled ? "Büyük işlerde açık" : "Kapalı"}>
      <Row id="self-review" title="Büyük işleri bitirmeden dene" desc="Model, gerçek kod işlerini teslim etmeden önce kendi dener ve bulduğu hatayı düzeltir. Sohbette ve küçük işlerde çalışmaz; çalıştığında yanıt daha geç biter.">
        <Switch label="Büyük işleri bitirmeden dene" checked={config.enabled} disabled={switches.saving === "self-review"} onChange={(v) => switches.change("self-review", v)} />
      </Row>
    </Module>
  );
}
