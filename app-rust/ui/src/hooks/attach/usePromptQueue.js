import { api } from '../../api.js';
import { writeStored } from '../../utils/app/storage.js';

// Model meşgulken mesajı kuyruğa alma.
export function usePromptQueue({
  setInput, setAttachedDocs, setAttachUrl, toast, attachedDocs, attachUrl, activeSessionRef, sessionId,
  setSessionId, setSessionCtxById, loadSessions, setQueuedItems, compactingRef, onEnqueuedDuringBusy,
  modelLoadingRef,
}) {
  const returnToComposer = (text, docs) => {
    setInput(text);
    if (docs.length > 0) setAttachedDocs(docs);
  };

  /** Kuyruk yalnız metin taşır; görsel sessizce düşmesin ya da başka mesaja yapışmasın. */
  const refuseImage = (giveBack, own) => {
    giveBack();
    if (own) setAttachUrl(own.image);
    toast("Görselli mesaj sıraya giremez; yanıt bitince gönder.", "err");
  };

  // `own` verilirse mesaj kutudan gelmemiştir (düzenleme, yeniden üretme); kutudaki yazı ve ekler yerinde kalır.
  const enqueuePrompt = async (txt, own = null) => {
    const rawClean = (txt || "").trim();
    const docsSnap = own ? own.docs || [] : Array.isArray(attachedDocs) ? attachedDocs : [];
    const giveBack = () => returnToComposer(rawClean, docsSnap);
    if (own ? own.image : attachUrl) return refuseImage(giveBack, own);
    if (!rawClean && docsSnap.length === 0) return;
    let clean = rawClean;
    if (docsSnap.length > 0) {
      const prefix = docsSnap
        .map((d) => `[Ekli Belge: ${d.filename}]\n${d.text}`)
        .join("\n\n");
      clean = `${prefix}\n\n${rawClean || "Bu dosyaları incele ve özetle."}`;
    }
    // Çift tıklama / hızlı Enter tekrarında çift kuyruk kaydını önlemek için girdiyi anında temizle
    if (!own) {
      setInput("");
      if (docsSnap.length > 0) setAttachedDocs([]);
    }
    let sid = activeSessionRef?.current || sessionId;
    const initialSid = sid;
    if (!sid) {
      try {
        const s = await api("/api/sessions", {
          method: "POST",
        });
        if (activeSessionRef && activeSessionRef.current !== initialSid) {
          return;
        }
        sid = s.id;
        if (activeSessionRef) activeSessionRef.current = sid;
        setSessionId?.(sid);
        writeStored("minus-last-session", sid);
        setSessionCtxById?.((prev) => ({ ...prev, [sid]: 0 }));
        loadSessions?.();
      } catch (e) {
        giveBack();
        toast(`Sohbet açılamadı: ${e.message}`, "err");
        return;
      }
    }
    try {
      const res = await api(`/api/queue/${encodeURIComponent(sid)}`, {
        method: "POST",
        body: JSON.stringify({ content: clean }),
      });
      if (activeSessionRef && activeSessionRef.current !== sid) {
        return;
      }
      if (res?.ok === false) {
        giveBack();
        toast(res.error || "Mesaj kuyruğa eklenemedi.", "err");
        return;
      }
      if (res?.id) {
        setQueuedItems((prev) => [...prev, { id: res.id, content: clean }]);
      } else {
        api(`/api/queue/${encodeURIComponent(sid)}`)
          .then((q) => {
            if (!activeSessionRef || activeSessionRef.current === sid) {
              setQueuedItems(Array.isArray(q?.items) ? q.items : []);
            }
          })
          .catch(() => {});
      }
      if (compactingRef?.current) {
        onEnqueuedDuringBusy?.();
        toast("Mesajın sıraya girdi, özetleme bitince gönderilecek.");
      } else if (modelLoadingRef?.current) {
        onEnqueuedDuringBusy?.();
        toast("Mesajın sıraya girdi, model hazır olunca gönderilecek.");
      } else {
        toast("Mesajın sıraya girdi, yanıt bitince gönderilecek.");
      }
    } catch (e) {
      giveBack();
      toast(e.message, "err");
    }
  };
  return { enqueuePrompt };
}
