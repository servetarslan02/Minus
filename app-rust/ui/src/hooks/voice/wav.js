// Mikrofon kaydını ses tanımanın beklediği 16 kHz tek kanallı WAV'a çevirir.
const RATE = 16000;

async function decode(blob) {
  const AC = window.AudioContext || window.webkitAudioContext;
  if (!AC) throw new Error("No AudioContext");
  const ac = new AC();
  try {
    return await ac.decodeAudioData(await blob.arrayBuffer());
  } finally {
    await ac.close().catch(() => {});
  }
}

async function toMono(audioBuf) {
  const OAC = window.OfflineAudioContext || window.webkitOfflineAudioContext;
  if (OAC && audioBuf.sampleRate !== RATE) {
    const oac = new OAC(1, Math.max(1, Math.round(audioBuf.duration * RATE)), RATE);
    const srcNode = oac.createBufferSource();
    srcNode.buffer = audioBuf;
    srcNode.connect(oac.destination);
    srcNode.start(0);
    const rendered = await oac.startRendering();
    return { samples: rendered.getChannelData(0), rate: RATE };
  }
  const channels = Math.max(1, audioBuf.numberOfChannels);
  const samples = new Float32Array(audioBuf.length);
  for (let i = 0; i < audioBuf.length; i++) {
    let sum = 0;
    for (let c = 0; c < channels; c++) sum += audioBuf.getChannelData(c)[i];
    samples[i] = sum / channels;
  }
  return { samples, rate: audioBuf.sampleRate || RATE };
}

// Kısık PC mikrofonlarını güvenli şekilde yükseltir.
function gainFor(samples) {
  let peak = 0;
  for (let i = 0; i < samples.length; i++) peak = Math.max(peak, Math.abs(samples[i]));
  return peak >= 0.004 && peak < 0.35 ? 0.75 / peak : 1.0;
}

function encodeWav({ samples, rate }) {
  const gain = gainFor(samples);
  const len = samples.length;
  const buf = new ArrayBuffer(44 + len * 2);
  const view = new DataView(buf);
  const text = (off, s) => { for (let i = 0; i < s.length; i++) view.setUint8(off + i, s.charCodeAt(i)); };
  text(0, "RIFF");
  view.setUint32(4, 36 + len * 2, true);
  text(8, "WAVE");
  text(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  text(36, "data");
  view.setUint32(40, len * 2, true);
  for (let i = 0; i < len; i++) {
    const s = Math.max(-1, Math.min(1, samples[i] * gain));
    view.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
  }
  return new Uint8Array(buf);
}

function toBase64(bytes) {
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x4000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x4000));
  return btoa(bin);
}

function readAsDataUrl(blob) {
  return new Promise((resolve, reject) => {
    const fr = new FileReader();
    fr.onload = () => resolve(String(fr.result || ""));
    fr.onerror = reject;
    fr.readAsDataURL(blob);
  });
}

/** WAV'a çevrilemeyen kayıt olduğu gibi gönderilir. */
export async function blobToWavBase64(blob) {
  try {
    return { base64: toBase64(encodeWav(await toMono(await decode(blob)))), mime: "audio/wav" };
  } catch {
    return { base64: await readAsDataUrl(blob), mime: blob.type || "audio/webm" };
  }
}
