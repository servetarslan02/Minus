import React, { useEffect, useEffectEvent, useMemo, useRef } from "react";
import { Copy, ScrollText } from "lucide-react";
import { copyText } from "../../../utils/files/clipboard.js";
import { Button } from "../../common/ui.jsx";
import { EmptyState, IconButton, Nothing, SearchInput } from "../common/StudioPrimitives.jsx";

const sizeOf = (b) => (b >= 1048576 ? `${(b / 1048576).toLocaleString("tr-TR", { maximumFractionDigits: 1 })} MB` : `${Math.max(1, Math.round(b / 1024))} KB`);
const NAMES = [[/^strata-server/, "Strata motoru"], [/^strata-/, "Strata (pencere)"], [/^llama-server\.out/, "llama çıktısı"], [/^llama-server/, "llama motoru"], [/^minus\.log/, "Minus"], [/^denetim-/, "Araç çağrıları"], [/^audiocpp/, "Ses"], [/^agent-api/, "Ajan sunucusu"]];
const rankOf = (file) => (NAMES.findIndex(([re]) => re.test(file)) + 1 || 99);
const nameOf = (file) => NAMES.find(([re]) => re.test(file))?.[1];

export default function LogsPage({ logs, logName, logQ, setLogQ, logContent, openLog, isBusy, toast }) {
  const files = useMemo(() => logs.filter((l) => l.size > 0 && /\.(log|jsonl|txt)$/i.test(l.name)).sort((a, b) => rankOf(a.name) - rankOf(b.name) || b.name.localeCompare(a.name)), [logs]);
  const openFirst = useEffectEvent(() => !logName && files.length && openLog((files.find((f) => f.name === "strata-server.log") || files[0]).name));
  useEffect(() => void openFirst(), [files]);
  const box = useRef(null);
  // Son yazılanlar altta: açılınca oraya inilir.
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [logContent]);
  const filter = () => logName && openLog(logName);
  return (
    <div className="st-split">
      <aside>
        <div className="st-scroll">
          {!files.length && <Nothing>Kayıt dosyası yok.</Nothing>}
          {files.map((l) => (
            <div key={l.name} className="st-side" data-active={logName === l.name || undefined}>
              <button type="button" onClick={() => openLog(l.name)}>
                <strong title={l.name}>{nameOf(l.name) || l.name}</strong>
                <small>{nameOf(l.name) ? `${l.name}, ` : ""}{sizeOf(l.size)}</small>
              </button>
            </div>
          ))}
        </div>
      </aside>
      <main>
        {logName ? (
          <>
            <div className="flex items-center gap-2">
              <SearchInput value={logQ} onChange={setLogQ} placeholder="İçinde geçen söz" className="flex-1" onKeyDown={(e) => e.key === "Enter" && filter()} />
              <Button size="md" variant="secondary" disabled={isBusy("openLog")} onClick={filter}>{isBusy("openLog") ? "Okunuyor…" : "Süz"}</Button>
              <IconButton icon={Copy} label="Kaydı kopyala" disabled={!logContent} onClick={async () => (await copyText(logContent)) && toast?.("Kayıt kopyalandı.")} />
            </div>
            <pre ref={box} className="st-code flex-1 min-h-0">{logContent}</pre>
            <p className="text-[12.5px] text-[var(--text-muted)]">{logName}, son 250 satır</p>
          </>
        ) : (
          <EmptyState icon={ScrollText} title="Bir kayıt seç" />
        )}
      </main>
    </div>
  );
}
