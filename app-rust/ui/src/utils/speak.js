import { apiOk } from "../api.js";

// Yanıtlar buluttaki sesle okunur. Bir parça çalarken gelen cümleler birikip tek istekte gider; böylece istek sayısı
// (ücretsiz kota) az kalır. Bulut yanıt vermezse Windows'un sesi devralır.
const MAX_CHARS = 3000;
let waiting = [];
let working = null;
let player = null;

const windowsVoice = (text, signal) => new Promise((done) => {
  if (!window.speechSynthesis) return done();
  const u = new SpeechSynthesisUtterance(text);
  u.lang = "tr-TR";
  u.onend = u.onerror = () => done();
  signal.addEventListener("abort", () => window.speechSynthesis.cancel());
  window.speechSynthesis.speak(u);
  return undefined;
});

async function play(text, signal) {
  let sound;
  try {
    sound = await apiOk("/api/audio/tts", { method: "POST", signal, timeoutMs: 90_000, body: JSON.stringify({ input: text }) });
  } catch (e) {
    if (!signal.aborted) console.warn("bulut sesi alınamadı, Windows sesiyle okunuyor:", e.message);
    return signal.aborted ? undefined : windowsVoice(text, signal);
  }
  if (signal.aborted) return undefined;
  player = new Audio(`data:${sound.mime};base64,${sound.audio_base64}`);
  return new Promise((done) => {
    player.onended = player.onerror = () => done();
    signal.addEventListener("abort", () => {
      player.pause();
      done();
    });
    player.play().catch(() => done());
  });
}

/** Okunacak sıraya ekler. */
export function speak(text) {
  const clean = String(text || "").replace(/```[\s\S]*?```/g, " ").replace(/[`*_#>[\]()|]/g, " ").replace(/\s+/g, " ").trim();
  if (clean.length < 2) return;
  waiting.push(clean.slice(0, MAX_CHARS));
  if (working) return;
  const run = new AbortController();
  working = run;
  (async () => {
    while (waiting.length && !run.signal.aborted) {
      let next = waiting.shift();
      while (waiting.length && next.length + waiting[0].length < MAX_CHARS) next += ` ${waiting.shift()}`;
      await play(next, run.signal);
    }
    if (working === run) working = null;
  })();
}

/** Okumayı hemen keser. */
export function hush() {
  waiting = [];
  working?.abort();
  working = null;
  window.speechSynthesis?.cancel();
}

if (typeof window !== "undefined") window.addEventListener("minus:tts-barge-in", hush);
