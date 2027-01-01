import React from "react";
import { Button, MinusLogo, Mark } from "../ui.jsx";
import { activeTitle } from "../../utils/pickModels.js";
import { QUICK_PROMPTS } from "./ChatWidgets.jsx";

/** Boş sohbet. Model yoksa ya da kapalıysa önce onu söyler: soru o hâlde yanıtsız kalır. */
export default function ChatWelcome({ ctx }) {
  const { activeEngineLabel, activeModel, greeting, modelsData, modelUp, openStudio, sendMessage } = ctx;
  const name = activeTitle(modelsData?.models, activeModel);
  const noModel = Array.isArray(modelsData?.models) && !modelsData.models.length && !modelUp;
  return (
    <div className="welcome">
      <MinusLogo size={44} />
      <h2>{greeting}, ne yapalım?</h2>
      <p className="welcome-model">
        <Mark state={modelUp ? "on" : "off"} />
        <span className="truncate">{noModel ? "Henüz model eklenmemiş" : modelUp ? [name, activeEngineLabel].filter(Boolean).join(", ") : `${name || "Model"} kapalı`}</span>
        {!modelUp && <Button size="xs" variant={noModel ? "primary" : "secondary"} onClick={() => openStudio("models")}>{noModel ? "Model ekle" : "Modellere git"}</Button>}
      </p>
      <ul>
        {QUICK_PROMPTS.map((q) => (
          <li key={q.cmd}>
            <button type="button" onClick={() => sendMessage(q.cmd)}>
              <span className="set-tile" data-tone={q.tone}><q.icon className="w-[18px] h-[18px]" aria-hidden="true" /></span>
              <span className="pop-text">
                {q.title}
                <small>{q.desc}</small>
              </span>
            </button>
          </li>
        ))}
      </ul>
      <p className="welcome-keys">
        <span><kbd>@</kbd> dosya ekler</span>
        <span><kbd>/</kbd> komutları açar</span>
        <span><kbd>Ctrl P</kbd> her şeyi arar</span>
      </p>
    </div>
  );
}
