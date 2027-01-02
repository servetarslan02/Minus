import React, { useCallback, useEffect, useState } from "react";
import { api } from "../../../api.js";
import { Tabs } from "../common/StudioPrimitives.jsx";
import MemoryEpisodes from "./MemoryEpisodes.jsx";
import MemoryGraph from "./MemoryGraph.jsx";
import MemoryItems from "./MemoryItems.jsx";

/** Sohbetten kendiliğinden öğrenme: anahtarı, son sonucu ve sağlayıcı anahtarının olup olmadığı. */
function useAutoLearn(toast) {
  const [cfg, setCfg] = useState(null);
  const loadAutoExtractCfg = useCallback(async () => {
    try {
      const r = await api("/api/memory/auto-extract/config");
      if (r.ok) setCfg({ enabled: Boolean(r.enabled), last: r.last || null, hasKey: r.has_key !== false });
    } catch (err) {
      toast?.(`Otomatik çıkarım ayarı okunamadı: ${err?.message || "Ağ hatası"}`, "err");
    }
  }, [toast]);
  useEffect(() => {
    loadAutoExtractCfg();
  }, [loadAutoExtractCfg]);
  const toggle = async (enabled) => {
    setCfg((c) => ({ ...c, enabled }));
    try {
      await api("/api/memory/auto-extract/config", { method: "POST", body: JSON.stringify({ enabled }) });
    } catch (err) {
      setCfg((c) => ({ ...c, enabled: !enabled }));
      toast?.(`Ayar kaydedilemedi: ${err.message}`, "err");
    }
  };
  return { ...cfg, known: Boolean(cfg), toggle };
}

const TABS = ["items", "episodic", "graph"];

export default function MemoryPage(props) {
  const [tab, setTab] = useState(TABS.includes(props.place.sub) ? props.place.sub : "items");
  const learn = useAutoLearn(props.toast);
  return (
    <div className="flex flex-col gap-6">
      <Tabs
        value={tab}
        onChange={setTab}
        label="Hafıza"
        options={[
          { value: "items", label: "Hatırladıkları", count: props.memData?.stats?.memory_items },
          { value: "episodic", label: "Görev geçmişi" },
          { value: "graph", label: "Bilgi grafı" },
        ]}
      />
      {tab === "items" && <MemoryItems {...props} learn={learn} />}
      {tab === "episodic" && <MemoryEpisodes episodes={props.memData?.episodes || []} toast={props.toast} go={props.go} />}
      {tab === "graph" && <MemoryGraph toast={props.toast} />}
    </div>
  );
}
