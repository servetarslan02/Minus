import { apiOk } from "../../api.js";
import { MAX_PIECE, createReader, pieces } from "./speechText.js";

// Yanıtlar buluttaki sesle okunur. Bir parça çalarken gelen cümleler birikip tek istekte gider (istek sayısı, yani
// ücretsiz kota az kalır) ve sıradaki parçanın sesi önceden istenir. Bulut yanıt vermezse Windows'un sesi devralır.
let waiting = [];
let working = null;
let read = createReader();

const windowsVoice = (text, signal) => new Promise((done) => {
  if (!window.speechSynthesis) return done();
  const u = new SpeechSynthesisUtterance(text);
  u.lang = "tr-TR";
  u.onend = u.onerror = () => done();
  signal.addEventListener("abort", () => window.speechSynthesis.cancel(), { once: true });
  window.speechSynthesis.speak(u);
  return undefined;
});

const fetchSound = (text, signal) => apiOk("/api/audio/tts", { method: "POST", signal, timeoutMs: 90_000, body: JSON.stringify({ input: text }) })
  .catch((e) => {
    if (!signal.aborted) console.warn("bulut sesi alınamadı, Windows sesiyle okunuyor:", e.message);
    return null;
  });

async function play({ text, sound }, signal) {
  const got = await sound;
  if (signal.aborted) return undefined;
  if (!got) return windowsVoice(text, signal);
  const player = new Audio(`data:${got.mime};base64,${got.audio_base64}`);
  return new Promise((done) => {
    player.onended = player.onerror = () => done();
    signal.addEventListener("abort", () => {
      player.pause();
      done();
    }, { once: true });
    player.play().catch(() => done());
  });
}

const take = (signal) => {
  if (!waiting.length) return null;
  let text = waiting.shift();
  while (waiting.length && text.length + waiting[0].length < MAX_PIECE) text += ` ${waiting.shift()}`;
  return { text, sound: fetchSound(text, signal) };
};

/** Okunacak sıraya ekler. */
export function speak(raw) {
  const clean = read(raw);
  if (!clean) return;
  waiting.push(...pieces(clean));
  if (working) return;
  const run = new AbortController();
  working = run;
  (async () => {
    let next = take(run.signal);
    while (next && !run.signal.aborted) {
      const current = next;
      const playing = play(current, run.signal);
      next = take(run.signal);
      await playing;
      next ||= take(run.signal);
    }
    if (working === run) working = null;
  })();
}

/** Yanıt bitti: açık kalmış kod bloğu sonraki yanıtı susturmasın. */
export function endAnswer() {
  read = createReader();
}

/** Okumayı hemen keser. */
export function hush() {
  waiting = [];
  working?.abort();
  working = null;
  endAnswer();
  globalThis.window?.speechSynthesis?.cancel();
}

if (typeof window !== "undefined") window.addEventListener("minus:tts-barge-in", hush);
