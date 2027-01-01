import React from "react";
import { Check, Copy } from "lucide-react";
import { PanelButton } from "../SidePanel.jsx";
import { Choices, Module, Output, Row, Switch } from "../settings/kit.jsx";

export default function V4ProxyGatewayRow({ endpoints, agents, origin, agent, setAgent, lean, setLean, profile, copiedId, copyText }) {
  return (
    <>
      <Module id="programs" sub={agents.map((a) => a.label).join(", ")}>
        <Row id="agents" title="Program" desc="Aşağıdaki komutu PowerShell'de çalıştır; program Minus'taki modelle açılır.">
          <Choices label="Program" value={agent} onChange={setAgent} options={agents.map((a) => ({ value: a.id, label: a.label }))} />
        </Row>
        <Row title="Az bellek kullan" desc="Programın gönderdiği fazladan bilgiyi kısar.">
          <Switch label="Az bellek kullan" checked={lean} onChange={setLean} />
        </Row>
        <Output className="pt-3" text={profile?.powershell_command || profile?.powershell_snippet || ""} placeholder="Komut hazırlanıyor" label="Başlatma komutu" />
      </Module>
      <Module id="addresses" sub="Başka programlara yazacağın adresler">
        <div data-setting="endpoints">
          {endpoints.map((ep) => (
            <div key={ep.path} className="set-endpoint">
              <span className="w-44 shrink-0">{ep.label}</span>
              <code className="font-mono">{origin}{ep.path}</code>
              <PanelButton icon={copiedId === ep.path ? Check : Copy} label={copiedId === ep.path ? "Kopyalandı" : `${ep.label} adresini kopyala`} iconClassName="!w-3.5 !h-3.5" onClick={() => copyText(`${origin}${ep.path}`, ep.path)} />
            </div>
          ))}
        </div>
      </Module>
    </>
  );
}
