import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const hooksDir = path.resolve(__dirname, "../hooks");
const v4Dir = path.resolve(__dirname, "../components/v4");

test("useVoiceMic aborts in-flight STT on restart/unmount and guards stale completions", () => {
  const src = fs.readFileSync(path.join(hooksDir, "useVoiceMic.js"), "utf8");
  assert.match(src, /sttAbortRef\s*=\s*useRef\(null\)/, "sttAbortRef tanımlı olmalı");
  assert.match(src, /new AbortController\(\)/, "STT isteği için AbortController oluşturulmalı");
  assert.match(src, /signal:\s*ctrl\.signal/, "api('/api/audio/stt') çağrısına signal geçilmeli");
  assert.match(src, /e\?\.name === "AbortError"/, "AbortError kullanıcıya hata toast'ı olarak basılmamalı");
  assert.match(
    src,
    /await blobToWavBase64\(blob\);[\s\S]{0,160}startGenRef\.current !== myGen/,
    "blobToWavBase64 sonrası nesil/mount kontrolü olmalı"
  );
  assert.match(
    src,
    /await api\("\/api\/audio\/stt"[\s\S]{0,300}startGenRef\.current !== myGen/,
    "STT yanıtı sonrası nesil/mount kontrolü olmalı"
  );
  assert.match(
    src,
    /releaseMic = useEffectEvent\([\s\S]{0,160}sttAbortRef\.current\?\.abort\(\)[\s\S]*mountedRef\.current = false;\s*releaseMic\(\)/,
    "unmount sırasında aktif STT isteği iptal edilmeli"
  );
});

test("V4CreativeTab cancels speechSynthesis on unmount and on minus:tts-barge-in", () => {
  const src = fs.readFileSync(path.join(v4Dir, "V4CreativeTab.jsx"), "utf8");
  assert.match(
    src,
    /addEventListener\("minus:tts-barge-in",\s*onBargeIn\)/,
    "barge-in olayı dinlenmeli"
  );
  assert.match(
    src,
    /removeEventListener\("minus:tts-barge-in",\s*onBargeIn\)/,
    "unmount sırasında barge-in dinleyicisi temizlenmeli"
  );
  assert.match(
    src,
    /clearTimeout\(reloadTimerRef\.current\);[\s\S]{0,120}window\.speechSynthesis\?\.cancel\(\)/,
    "unmount sırasında speechSynthesis iptal edilmeli"
  );
});
