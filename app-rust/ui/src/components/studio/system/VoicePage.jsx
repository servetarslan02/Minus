import React, { useEffect, useState } from "react";
import { Button } from "../../common/ui.jsx";
import { Section } from "../common/StudioPrimitives.jsx";
import { SettingRow, ToggleSwitch } from "../common/SettingControls.jsx";
import { hush, speak } from "../../../utils/chat/speak.js";

export default function VoicePage({ autoSpeak, onToggleAutoSpeak }) {
  const [text, setText] = useState("Merhaba, sesim böyle geliyor. Nasıl, beğendin mi?");
  useEffect(() => hush, []);

  return (
    <>
      <div className="st-list">
        <SettingRow id="auto-speak" title="Yanıtları sesli oku" desc="Asistan yazarken yanıtı kendiliğinden okur.">
          <ToggleSwitch label="Yanıtları sesli oku" checked={autoSpeak} onChange={onToggleAutoSpeak} />
        </SettingRow>
      </div>
      <Section title="Sesi dene" desc="Mikrofon kaydın ve okunan metin, kayıtlı Google ve Cloudflare anahtarlarınla buluta gider.">
        <textarea className="ui-input w-full min-h-[84px] resize-y" value={text} onChange={(e) => setText(e.target.value)} aria-label="Okunacak metin" />
        <div className="st-acts mt-3">
          <Button size="md" variant="primary" disabled={!text.trim()} onClick={() => { hush(); speak(text); }}>Oku</Button>
          <Button size="md" variant="secondary" onClick={hush}>Sustur</Button>
        </div>
      </Section>
    </>
  );
}
