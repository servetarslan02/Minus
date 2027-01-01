import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useRef, useState } from "react";
import { Trash2 } from "lucide-react";
import { api, apiOk } from "../../api.js";
import { Button } from "../ui.jsx";
import { PanelButton } from "../SidePanel.jsx";
import { CopyButton, Field, Many, Module } from "../settings/kit.jsx";
import StartCharacterChat from "./StartCharacterChat.jsx";
import V4AudioPipelineCard from "./V4AudioPipelineCard.jsx";

/** `part`: "voice" ses sayfası, "characters" karakterler ve şablonlar. */
export default function V4CreativeTab({ part, toast, onStatusChange, autoSpeak, onToggleAutoSpeak }) {
  const [audioStatus, setAudioStatus] = useState({ whisper_running: false, tts_running: false });
  const [ttsText, setTtsText] = useState("Merhaba, ben Minus. Sesim böyle.");
  const [streamSentences, setStreamSentences] = useState([]);

  const [characters, setCharacters] = useState([]);
  const [adding, setAdding] = useState("");
  const [charForm, setCharForm] = useState({ name: "", system_prompt: "", first_message: "", tags: "" });

  const [templates, setTemplates] = useState([]);
  const [tplForm, setTplForm] = useState({ title: "", category: "genel", content: "" });
  const reloadTimerRef = useRef(null);
  const mountedRef = useRef(true);
  const streamAbortRef = useRef(null);
  const playerRef = useRef(null);

  const [busy, setBusy] = useState({});
  const loadSeqRef = useRef(0);
  useEffect(() => {
    mountedRef.current = true;
    const onBargeIn = () => {
      try {
        window.speechSynthesis?.cancel();
      } catch {}
    };
    window.addEventListener("minus:tts-barge-in", onBargeIn);
    return () => {
      mountedRef.current = false;
      streamAbortRef.current?.abort();
      playerRef.current?.pause();
      window.removeEventListener("minus:tts-barge-in", onBargeIn);
      clearTimeout(reloadTimerRef.current);
      try {
        window.speechSynthesis?.cancel();
      } catch {}
    };
  }, []);

  const loadAll = async () => {
    const seq = ++loadSeqRef.current;
    let problem = "";
    const failed = (e) => {
      problem = e.message;
      return null;
    };
    try {
      const [aR, cR, tR] = await Promise.all([
        api("/api/audio/status").catch(() => null),
        api("/api/characters").catch(failed),
        api("/api/library/templates").catch(failed),
      ]);
      if (!mountedRef.current || loadSeqRef.current !== seq) return;
      if (aR) setAudioStatus(aR);
      if (cR) setCharacters(cR.characters || []);
      if (tR) setTemplates(tR.templates || []);
      if (problem) toast?.(`Karakterler ya da şablonlar okunamadı: ${problem}`, "err");
    } catch {
      /* noop */
    }
  };

  useEffect(() => {
    loadAll();
  }, []);

  const audioCtrl = async (service, action) => {
    setBusy((b) => ({ ...b, [`${service}_${action}`]: true }));
    try {
      const r = await api("/api/audio/control", {
        method: "POST",
        body: JSON.stringify({ service, action }),
      });
      toast?.(
        r.ok ? `${service === "tts" ? "Seslendirme" : "Konuşma tanıma"} ${action === "start" ? "başlatıldı" : "durduruldu"}.` : r.error || "Hata",
        r.ok ? "ok" : "err"
      );
      clearTimeout(reloadTimerRef.current);
      reloadTimerRef.current = setTimeout(() => {
        loadAll();
        onStatusChange?.();
      }, 600);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, [`${service}_${action}`]: false }));
    }
  };

  /** Metni ses sunucusuna okutur, ses bitince döner. `signal` iptal edilirse ses hemen kesilir. */
  const playFromServer = async (text, signal) => {
    const r = await apiOk("/api/audio/tts", { method: "POST", signal, timeoutMs: 120_000, body: JSON.stringify({ input: text, voice: "alloy" }) });
    playerRef.current?.pause();
    const player = new Audio(`data:${r.mime};base64,${r.audio_base64}`);
    playerRef.current = player;
    await new Promise((resolve, reject) => {
      player.onended = player.onpause = resolve;
      player.onerror = () => reject(new Error("Gelen ses çalınamadı."));
      signal?.addEventListener("abort", () => player.pause());
      player.play().catch(reject);
    });
  };

  const testTtsServer = async () => {
    if (!ttsText.trim()) return;
    setBusy((b) => ({ ...b, tts: true }));
    try {
      await playFromServer(ttsText.trim());
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, tts: false }));
    }
  };

  const speakBrowser = () => {
    if (!("speechSynthesis" in window)) return toast?.("Tarayıcı ses sentezini desteklemiyor.", "err");
    window.speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(ttsText);
    u.lang = "tr-TR";
    window.speechSynthesis.speak(u);
  };

  const runSentenceStream = async () => {
    if (!ttsText.trim() || busy.streamTts) return;
    streamAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    streamAbortRef.current = ctrl;
    setBusy((b) => ({ ...b, streamTts: true }));
    try {
      const r = await api("/api/audio/tts/stream-sentences", {
        method: "POST",
        signal: ctrl?.signal,
        body: JSON.stringify({ text: ttsText.trim() }),
      });
      if (!mountedRef.current || ctrl?.signal.aborted) return;
      const list = r.sentences || [];
      setStreamSentences(list);
      toast?.(`${list.length} cümleye ayrıldı.`);
      if (r.tts_server_running) {
        for (const s of list) {
          if (ctrl?.signal.aborted) break;
          await playFromServer(s, ctrl?.signal);
        }
      } else if ("speechSynthesis" in window && list.length > 0) {
        window.speechSynthesis.cancel();
        for (const s of list) {
          const u = new SpeechSynthesisUtterance(s);
          u.lang = "tr-TR";
          window.speechSynthesis.speak(u);
        }
      }
    } catch (e) {
      if (e?.name !== "AbortError" && mountedRef.current) toast?.(e.message, "err");
    } finally {
      if (streamAbortRef.current === ctrl) streamAbortRef.current = null;
      if (mountedRef.current) setBusy((b) => ({ ...b, streamTts: false }));
    }
  };

  const saveCharacter = async () => {
    if (!charForm.name.trim()) return toast?.("Karakter adı gerekli.", "err");
    setBusy((b) => ({ ...b, char: true }));
    try {
      const r = await api("/api/characters", {
        method: "POST",
        body: JSON.stringify(charForm),
      });
      if (r.ok) {
        setCharForm({ name: "", system_prompt: "", first_message: "", tags: "" });
        setAdding("");
        toast?.("Karakter kaydedildi.");
        loadAll();
      } else {
        toast?.(r.error || "Kaydedilemedi.", "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, char: false }));
    }
  };

  const saveTemplate = async () => {
    if (!tplForm.title.trim() || !tplForm.content.trim()) {
      return toast?.("Başlık ve içerik gerekli.", "err");
    }
    setBusy((b) => ({ ...b, tpl: true }));
    try {
      const r = await api("/api/library/templates", {
        method: "POST",
        body: JSON.stringify(tplForm),
      });
      if (r.ok) {
        setTplForm({ title: "", category: "genel", content: "" });
        setAdding("");
        toast?.("Şablon eklendi.");
        loadAll();
      } else {
        toast?.(r.error || "Eklenemedi.", "err");
      }
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, tpl: false }));
    }
  };

  const deleteCharacter = async (id) => {
    const key = `del_char_${id}`;
    if (!id || busy[key]) return;
    const ok = await confirmAction({
      title: "Karakteri Sil",
      description: "Bu karakteri silmek istediğinize emin misiniz?",
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    setBusy((b) => ({ ...b, [key]: true }));
    try {
      await api(`/api/characters/${encodeURIComponent(id)}`, { method: "DELETE" });
      if (!mountedRef.current) return;
      toast?.("Karakter silindi.");
      loadAll();
    } catch (e) {
      if (mountedRef.current) toast?.(e.message, "err");
    } finally {
      if (mountedRef.current) setBusy((b) => ({ ...b, [key]: false }));
    }
  };

  const deleteTemplate = async (id) => {
    const key = `del_tpl_${id}`;
    if (!id || busy[key]) return;
    const ok = await confirmAction({
      title: "Şablonu Sil",
      description: "Bu şablonu silmek istediğinize emin misiniz?",
      confirmText: "Sil",
      tone: "danger",
    });
    if (!ok) return;
    setBusy((b) => ({ ...b, [key]: true }));
    try {
      await api(`/api/library/templates/${encodeURIComponent(id)}`, { method: "DELETE" });
      if (!mountedRef.current) return;
      toast?.("Şablon silindi.");
      loadAll();
    } catch (e) {
      if (mountedRef.current) toast?.(e.message, "err");
    } finally {
      if (mountedRef.current) setBusy((b) => ({ ...b, [key]: false }));
    }
  };

  if (part === "voice") {
    return (
      <V4AudioPipelineCard onRefresh={loadAll}
          audioStatus={audioStatus} audioCtrl={audioCtrl}
          ttsText={ttsText} setTtsText={setTtsText}
          speakBrowser={speakBrowser} testTtsServer={testTtsServer}
          runSentenceStream={runSentenceStream} streamSentences={streamSentences}
          busy={busy} autoSpeak={autoSpeak} onToggleAutoSpeak={onToggleAutoSpeak}
      />
    );
  }
  const itemRow = (item, title, text, note, remove, extra) => (
    <div key={item.id || title} className="set-item cv-row !items-start py-2.5">
      <div className="min-w-0 flex-1">
        <div className="set-item-line"><span className="truncate font-medium">{title}</span>{note && <span className="set-item-meta">{note}</span>}</div>
        <div className="set-item-desc">{text}</div>
        {item.first_message && <div className="set-item-desc">İlk mesajı: {item.first_message}</div>}
      </div>
      <span className="set-item-tail">
        {extra}
        <CopyButton text={text} label={`${title}: metni kopyala`} />
        {item.id != null && <PanelButton icon={Trash2} label={`${title}: sil`} danger iconClassName="!w-3.5 !h-3.5" onClick={() => remove(item.id)} />}
      </span>
    </div>
  );
  return (
    <>
      <Module id="characters" sub={characters.length ? `${characters.length} karakter` : "Asistanın bürüneceği roller"} actions={<Button aria-expanded={adding === "char"} onClick={() => setAdding((a) => (a === "char" ? "" : "char"))}>{adding === "char" ? "Vazgeç" : "Karakter ekle"}</Button>}>
        <form hidden={adding !== "char"} className="set-form" data-setting="characters" onSubmit={(e) => { e.preventDefault(); saveCharacter(); }}>
          <Field label="Adı" span={6}>
            <input value={charForm.name} onChange={(e) => setCharForm({ ...charForm, name: e.target.value })} className="ui-input" />
          </Field>
          <Field label="Etiketler" span={6}>
            <input value={charForm.tags} onChange={(e) => setCharForm({ ...charForm, tags: e.target.value })} placeholder="kod, oyun" className="ui-input" />
          </Field>
          <Field label="Rolü ve nasıl davranacağı">
            <textarea rows={3} value={charForm.system_prompt} onChange={(e) => setCharForm({ ...charForm, system_prompt: e.target.value })} className="ui-input" />
          </Field>
          <Field label="İlk mesajı" span={9}>
            <input value={charForm.first_message} onChange={(e) => setCharForm({ ...charForm, first_message: e.target.value })} placeholder="İsteğe bağlı" className="ui-input" />
          </Field>
          <div data-span={3} className="flex justify-end">
            <Button type="submit" variant="primary" className="!h-[34px]" disabled={busy.char || !charForm.name.trim()}>Karakteri kaydet</Button>
          </div>
        </form>
        <Many items={characters} noun="karakter" text={(c) => `${c.name} ${c.tags || ""}`} render={(c) => itemRow(c, c.name, c.system_prompt, c.tags, deleteCharacter, c.id && <StartCharacterChat character={c} toast={toast} />)} empty={adding !== "char" && "Henüz karakter yok"} />
      </Module>
      <Module id="templates" sub={templates.length ? `${templates.length} şablon` : "Sık kullandığın komutlar"} actions={<Button aria-expanded={adding === "tpl"} onClick={() => setAdding((a) => (a === "tpl" ? "" : "tpl"))}>{adding === "tpl" ? "Vazgeç" : "Şablon ekle"}</Button>}>
        <form hidden={adding !== "tpl"} className="set-form" data-setting="templates" onSubmit={(e) => { e.preventDefault(); saveTemplate(); }}>
          <Field label="Başlık" span={8}>
            <input value={tplForm.title} onChange={(e) => setTplForm({ ...tplForm, title: e.target.value })} className="ui-input" />
          </Field>
          <Field label="Kategori" span={4}>
            <input value={tplForm.category} onChange={(e) => setTplForm({ ...tplForm, category: e.target.value })} className="ui-input" />
          </Field>
          <Field label="Metin">
            <textarea rows={3} value={tplForm.content} onChange={(e) => setTplForm({ ...tplForm, content: e.target.value })} className="ui-input" />
          </Field>
          <div className="flex justify-end">
            <Button type="submit" variant="primary" disabled={busy.tpl || !tplForm.title.trim() || !tplForm.content.trim()}>Şablonu kaydet</Button>
          </div>
        </form>
        <Many items={templates} noun="şablon" text={(t) => `${t.title} ${t.category || ""}`} render={(t) => itemRow(t, t.title, t.content, t.category, deleteTemplate)} empty={adding !== "tpl" && "Henüz şablon yok"} />
      </Module>
    </>
  );
}
