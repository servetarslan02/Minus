import { confirmAction } from "../../utils/confirmDialog.js";
import React, { useEffect, useRef, useState } from "react";
import {
  Users,
  BookMarked,
  Plus,
  Copy,
  Check,
  Trash2,
} from "lucide-react";
import StartCharacterChat from "./StartCharacterChat.jsx";
import { api, apiOk } from "../../api.js";
import { Panel, Badge, Button } from "../ui.jsx";
import V4AudioPipelineCard from "./V4AudioPipelineCard.jsx";

export default function V4CreativeTab({ toast, refreshTick, onStatusChange }) {
  const [audioStatus, setAudioStatus] = useState({ whisper_running: false, tts_running: false });
  const [ttsText, setTtsText] = useState("Merhaba, Minus ses sistemi hazır. Cümle akışı aktif!");
  const [streamSentences, setStreamSentences] = useState([]);

  const [characters, setCharacters] = useState([]);
  const [charForm, setCharForm] = useState({ name: "", system_prompt: "", first_message: "", tags: "" });

  const [templates, setTemplates] = useState([]);
  const [tplForm, setTplForm] = useState({ title: "", category: "genel", content: "" });
  const [copiedTpl, setCopiedTpl] = useState(null);
  const copyTimerRef = useRef(null);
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
      clearTimeout(copyTimerRef.current);
      clearTimeout(reloadTimerRef.current);
      try {
        window.speechSynthesis?.cancel();
      } catch {}
    };
  }, []);

  const loadAll = async () => {
    const seq = ++loadSeqRef.current;
    try {
      const [aR, cR, tR] = await Promise.all([
        api("/api/audio/status").catch(() => null),
        api("/api/characters").catch(() => ({ characters: [] })),
        api("/api/library/templates").catch(() => ({ templates: [] })),
      ]);
      if (!mountedRef.current || loadSeqRef.current !== seq) return;
      if (aR) setAudioStatus(aR);
      setCharacters(cR.characters || []);
      setTemplates(tR.templates || []);
    } catch {
      /* noop */
    }
  };

  useEffect(() => {
    loadAll();
  }, [refreshTick]);

  const audioCtrl = async (service, action) => {
    setBusy((b) => ({ ...b, [`${service}_${action}`]: true }));
    try {
      const r = await api("/api/audio/control", {
        method: "POST",
        body: JSON.stringify({ service, action }),
      });
      toast?.(
        r.ok ? `${service.toUpperCase()} ${action === "start" ? "başlatıldı" : "durduruldu"}.` : r.error || "Hata",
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

  return (
    <div className="space-y-4">
      {/* Row 1: Audio Pipeline */}
      <V4AudioPipelineCard
        audioStatus={audioStatus} audioCtrl={audioCtrl} loadAll={loadAll}
        ttsText={ttsText} setTtsText={setTtsText}
        speakBrowser={speakBrowser} testTtsServer={testTtsServer}
        runSentenceStream={runSentenceStream} streamSentences={streamSentences}
        busy={busy}
      />

      {/* Row 2: Characters & Prompt Templates */}
      <div className="grid grid-cols-1 @3xl:grid-cols-2 gap-4">
        <Panel className="p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--info-soft)] border border-[var(--info-border)] flex items-center justify-center shrink-0">
                <Users className="w-4 h-4 text-[var(--info-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate tabular">
                Karakter Kartları ({characters.length})
              </h3>
            </div>
          </div>
          <div className="space-y-2.5">
            <div className="grid grid-cols-2 gap-2.5">
              <input
                value={charForm.name}
                onChange={(e) => setCharForm({ ...charForm, name: e.target.value })}
                placeholder="Karakter adı"
                className="ui-input !h-9 !rounded-xl text-xs"
              />
              <input
                value={charForm.tags}
                onChange={(e) => setCharForm({ ...charForm, tags: e.target.value })}
                placeholder="Etiketler (ör. kod, türkçe)"
                className="ui-input !h-9 !rounded-xl text-xs"
              />
            </div>
            <textarea
              rows={2}
              value={charForm.system_prompt}
              onChange={(e) => setCharForm({ ...charForm, system_prompt: e.target.value })}
              placeholder="Karakterin rolü ve davranış talimatı…"
              className="w-full ui-input !rounded-xl text-xs resize-y"
            />
            <input
              value={charForm.first_message}
              onChange={(e) => setCharForm({ ...charForm, first_message: e.target.value })}
              placeholder="İlk karşılama mesajı (isteğe bağlı)…"
              className="w-full ui-input !h-9 !rounded-xl text-xs"
            />
            <div className="flex justify-end">
              <Button
                size="xs"
                variant="primary"
                disabled={busy.char}
                onClick={saveCharacter}
                className="!h-8 !rounded-xl"
              >
                <Plus className="w-3.5 h-3.5" />
                Karakter Kaydet
              </Button>
            </div>
          </div>
          <div className="space-y-1.5 max-h-36 overflow-y-auto">
            {characters.length === 0 ? (
              <div className="text-[11px] text-[var(--text-muted)] text-center py-2">
                Kayıtlı karakter yok.
              </div>
            ) : (
              characters.map((c, i) => (
                <div
                  key={c.id || i}
                  className="flex items-start justify-between gap-2 px-3 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="text-[11.5px] font-semibold truncate">{c.name}</span>
                      {c.tags && <Badge tone="neutral">{c.tags}</Badge>}
                    </div>
                    <div className="text-[10.5px] text-[var(--text-muted)] line-clamp-2 mt-0.5">
                      {c.system_prompt}
                    </div>
                    {c.first_message && (
                      <div className="text-[10px] text-[var(--text-secondary)] italic line-clamp-1 mt-0.5">
                        İlk mesaj: {c.first_message}
                      </div>
                    )}
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    {c.id && <StartCharacterChat character={c} toast={toast} />}
                    <button
                      type="button"
                      title="Sistem talimatını kopyala"
                      onClick={() => {
                        navigator.clipboard?.writeText(c.system_prompt || "")?.catch?.(() => {});
                        setCopiedTpl(`char_${c.id || i}`);
                        toast?.("Karakter talimatı kopyalandı.");
                        clearTimeout(copyTimerRef.current);
                        copyTimerRef.current = setTimeout(() => setCopiedTpl(null), 1500);
                      }}
                      className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
                    >
                      {copiedTpl === `char_${c.id || i}` ? (
                        <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
                      ) : (
                        <Copy className="w-3.5 h-3.5" />
                      )}
                    </button>
                    {c.id && (
                      <button
                        type="button"
                        title="Karakteri sil"
                        onClick={() => deleteCharacter(c.id)}
                        className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-soft)] cursor-pointer transition"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>
              ))
            )}
          </div>
        </Panel>

        <Panel className="p-4 space-y-3.5">
          <div className="flex items-center justify-between gap-2 min-h-[32px]">
            <div className="flex items-center gap-2.5 min-w-0">
              <span className="w-8 h-8 rounded-xl bg-[var(--warning-soft)] border border-[var(--warning-border)] flex items-center justify-center shrink-0">
                <BookMarked className="w-4 h-4 text-[var(--warning-text)]" />
              </span>
              <h3 className="text-xs font-semibold text-[var(--text-primary)] truncate tabular">
                Hazır Komut Şablonları ({templates.length})
              </h3>
            </div>
          </div>
          <div className="space-y-2.5">
            <div className="grid grid-cols-3 gap-2.5">
              <input
                value={tplForm.title}
                onChange={(e) => setTplForm({ ...tplForm, title: e.target.value })}
                placeholder="Şablon başlığı"
                className="col-span-2 ui-input !h-9 !rounded-xl text-xs"
              />
              <input
                value={tplForm.category}
                onChange={(e) => setTplForm({ ...tplForm, category: e.target.value })}
                placeholder="Kategori"
                className="ui-input !h-9 !rounded-xl text-xs"
              />
            </div>
            <textarea
              rows={2}
              value={tplForm.content}
              onChange={(e) => setTplForm({ ...tplForm, content: e.target.value })}
              placeholder="Şablon içeriği…"
              className="w-full ui-input !rounded-xl text-xs resize-y"
            />
            <div className="flex justify-end">
              <Button
                size="xs"
                variant="primary"
                disabled={busy.tpl}
                onClick={saveTemplate}
                className="!h-8 !rounded-xl"
              >
                <Plus className="w-3.5 h-3.5" />
                Şablon Ekle
              </Button>
            </div>
          </div>
          <div className="space-y-1.5 max-h-36 overflow-y-auto">
            {templates.length === 0 ? (
              <div className="text-[11px] text-[var(--text-muted)] text-center py-2">
                Kayıtlı şablon yok.
              </div>
            ) : (
              templates.map((t, i) => (
                <div
                  key={t.id || i}
                  className="flex items-start justify-between gap-2 px-3 py-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <span className="text-[11.5px] font-semibold truncate">{t.title}</span>
                      <Badge tone="neutral">{t.category}</Badge>
                    </div>
                    <div className="text-[10.5px] text-[var(--text-muted)] line-clamp-2 mt-0.5">
                      {t.content}
                    </div>
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      title="Şablonu kopyala"
                      onClick={() => {
                        navigator.clipboard?.writeText(t.content || "")?.catch?.(() => {});
                        setCopiedTpl(t.id || i);
                        toast?.("Şablon kopyalandı.");
                        clearTimeout(copyTimerRef.current);
                        copyTimerRef.current = setTimeout(() => setCopiedTpl(null), 1500);
                      }}
                      className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
                    >
                      {copiedTpl === (t.id || i) ? (
                        <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
                      ) : (
                        <Copy className="w-3.5 h-3.5" />
                      )}
                    </button>
                    {t.id && (
                      <button
                        type="button"
                        title="Şablonu sil"
                        onClick={() => deleteTemplate(t.id)}
                        className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-soft)] cursor-pointer transition"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>
              ))
            )}
          </div>
        </Panel>
      </div>
    </div>
  );
}
