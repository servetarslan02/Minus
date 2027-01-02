import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const hooksDir = path.resolve(__dirname, "../hooks");
const studioDir = path.resolve(__dirname, "../components/studio");

test("useVoiceMic aborts in-flight STT on restart/unmount and guards stale completions", () => {
  const src = ["chat/useVoiceMic.js", "voice/transcribe.js", "voice/record.js"]
    .map((f) => fs.readFileSync(path.join(hooksDir, f), "utf8")).join("\n");
  assert.match(src, /sttAbortRef\s*=\s*useRef\(null\)/, "sttAbortRef tanımlı olmalı");
  assert.match(src, /new AbortController\(\)/, "STT isteği için AbortController oluşturulmalı");
  assert.match(src, /signal:\s*ctrl\.signal/, "api('/api/audio/stt') çağrısına signal geçilmeli");
  assert.match(src, /e\?\.name === "AbortError"/, "AbortError kullanıcıya hata toast'ı olarak basılmamalı");
  assert.match(src, /const stale = \(\) => [\s\S]{0,80}startGenRef\.current !== myGen/, "eskimiş kayıt denetimi nesil sayacına bakmalı");
  assert.match(
    src,
    /await blobToWavBase64\(blob\);\s*if \(stale\(\)/,
    "blobToWavBase64 sonrası nesil/mount kontrolü olmalı"
  );
  assert.match(
    src,
    /await api\("\/api\/audio\/stt"[\s\S]{0,300}if \(stale\(\)\)/,
    "STT yanıtı sonrası nesil/mount kontrolü olmalı"
  );
  assert.match(
    src,
    /releaseMic = useEffectEvent\([\s\S]{0,160}sttAbortRef\.current\?\.abort\(\)[\s\S]*mountedRef\.current = false;\s*releaseMic\(\)/,
    "unmount sırasında aktif STT isteği iptal edilmeli"
  );
});

test("sesli okuma barge-in ile ve Ses sayfası kapanınca susar", () => {
  const speak = fs.readFileSync(path.join(studioDir, "..", "..", "utils", "chat", "speak.js"), "utf8");
  assert.match(speak, /addEventListener\("minus:tts-barge-in", hush\)/, "barge-in olayı dinlenmeli");
  assert.match(speak, /working\?\.abort\(\)[\s\S]*speechSynthesis\?\.cancel\(\)/, "susturma bulut sesini de Windows sesini de kesmeli");
  assert.match(fs.readFileSync(path.join(studioDir, "system/VoicePage.jsx"), "utf8"), /useEffect\(\(\) => hush, \[\]\)/, "sayfa kapanınca susmalı");
});
