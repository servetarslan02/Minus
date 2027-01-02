import { sessionUrl } from "./utils/app/sessionUrl.js";
import { useEffect, useReducer, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { MousePointer2 } from "lucide-react";
import "./index.css";
import { readSseStream } from "./utils/stream/sseReader.js";
import { actionLine, EMPTY, panelReducer, plain } from "./utils/app/pcPanelState.js";

const ask = (what) => window.ipc?.postMessage(`pc:${what}`);
const LINGER_MS = 20000;
const HEADINGS = { "": "Minus bilgisayarı kullanıyor", done: "İş bitti", stopped: "Durduruldu", error: "Yanıt yarıda kaldı" };

function PcPanel({ first }) {
  const [sid, setSid] = useState(first);
  const [run, setRun] = useState(0);
  const [live, feed] = useReducer(panelReducer, EMPTY);
  const [stopping, setStopping] = useState(false);
  const [hover, setHover] = useState(false);
  const stopped = useRef(false);
  const thought = useRef(null);

  // Aynı panel sıradaki işi de gösterir; Rust tarafı sohbetin numarasını buradan verir.
  useEffect(() => {
    window.minusPc = (next) => {
      setSid(next);
      setRun((n) => n + 1);
    };
    return () => delete window.minusPc;
  }, []);

  useEffect(() => {
    const gone = new AbortController();
    stopped.current = false;
    setStopping(false);
    feed("reset");
    (async () => {
      try {
        const res = await fetch(sessionUrl(sid, "/stream"), { signal: gone.signal });
        if (res.ok && res.body && res.status !== 204) await readSseStream(res.body.getReader(), feed);
      } catch (e) {
        if (!gone.signal.aborted) console.error("canlı akış koptu", e);
      }
      if (gone.signal.aborted) return;
      feed([{ type: "ended", how: stopped.current ? "stopped" : "done" }]);
      ask("done");
    })();
    return () => gone.abort();
  }, [sid, run]);

  useEffect(() => {
    if (!live.over || hover) return undefined;
    const t = setTimeout(() => ask("close"), LINGER_MS);
    return () => clearTimeout(t);
  }, [live.over, hover]);

  useEffect(() => {
    const el = thought.current;
    // Sürerken son satırlar, bitince yanıtın başı görünür.
    if (el) el.scrollTop = live.over ? 0 : el.scrollHeight;
  }, [live.thought, live.over]);

  const stop = async () => {
    stopped.current = true;
    setStopping(true);
    try {
      await fetch(sessionUrl(sid, "/stop"), { method: "POST" });
    } catch {
      stopped.current = false;
      setStopping(false);
    }
  };

  const line = actionLine(live);
  return (
    <main className="pc-panel" data-over={live.over || undefined} onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)}>
      <header className="pc-head" onMouseDown={(e) => e.button === 0 && ask("drag")}>
        <MousePointer2 size={15} className="pc-cursor" aria-hidden />
        <span className="pc-title">{HEADINGS[live.over]}</span>
        {live.step > 0 && <span className="pc-step">{live.step}. adım</span>}
      </header>
      {!live.over && (
        <p className="pc-action" data-failed={live.failed || undefined} title={line.target}>
          {line.verb}
          {line.target && <span>{line.target}</span>}
        </p>
      )}
      <p className="pc-thought" ref={thought}>{plain(live.thought)}</p>
      <footer className="pc-foot">
        <button type="button" className="pc-open" onClick={() => ask("open")}>Minus&apos;u aç</button>
        {live.over
          ? <button type="button" className="pc-open" onClick={() => ask("close")}>Kapat</button>
          : <button type="button" className="pc-stop" onClick={stop} disabled={stopping}>{stopping ? "Duruyor" : "Durdur"}</button>}
      </footer>
    </main>
  );
}

createRoot(document.getElementById("root")).render(<PcPanel first={new URLSearchParams(window.location.search).get("sid") || ""} />);
