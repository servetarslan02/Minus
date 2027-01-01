import { useRef } from "react";
import { api, getAuthHeaders } from "../api.js";
import { appendBlock, dropPendingCompaction, settleToolBlocks } from "../utils/chatHelpers.js";
import { readSseStream } from "../utils/sseReader.js";
import { createApplyEventBatch } from "../utils/sseEventBatch.js";
import { BUILTIN_SLASH_COMMANDS } from "../utils/appConstants.js";

export function useChatStream({
  status,
  input, setInput, attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
  streaming, setStreaming, sessionId, setSessionId, setSessions,
  messages, setMessages, setSessionCtxById, setQueuedItems, setLatestCheckpoint,
  setBrowserOpen, setBrowserRefreshTick, setSlashOpen, setAtOpen,
  setTodos,
  effort,
  abortRef, streamingRef, activeSessionRef, atBottomRef, autoSpeakRef, turnRef, inputRef, sendMessageRef,
  compactingRef, modelLoadingRef, enqueuePromptRef,
  resetTurnMetrics, loadSessions, toast, runBuiltinSlashCommand,
}) {
  const pendingSteerRef = useRef(null);
  const streamGenRef = useRef(0);

  // Kutudan gelmeyen mesaj (kuyruk, yeniden üretme, düzenleme) kendi ekleriyle gider: kullanıcının kutuda hazırladığı yazı
  // ve ekler ne gönderilir ne silinir. `attachments: { docs, image }` mesajın ekleri, `fromComposer` kutudan geldiğidir.
  /** Yarım kalan işin devam düğmesi her durdurmadan sonra yeniden gelir; kayıt turun sonunda yazıldığı için biraz beklenir. */
  const refreshCheckpoint = async (sid, gen) => {
    for (const wait of [300, 1200, 3000]) {
      await new Promise((r) => setTimeout(r, wait));
      const r = await api(`/api/sessions/${encodeURIComponent(sid)}/checkpoint`).catch(() => null);
      if (activeSessionRef.current !== sid || streamGenRef.current !== gen || streamingRef?.current) return;
      setLatestCheckpoint?.(r?.checkpoint || null);
      if (r?.checkpoint && r.checkpoint.status !== "running") return;
    }
  };

  const sendMessage = async (overrideText, baseMessages, reattachOpts = null) => {
    const isSteer = Boolean(reattachOpts?.steer);
    const fromComposer = overrideText === undefined || Boolean(reattachOpts?.fromComposer);
    const own = reattachOpts?.attachments || (fromComposer ? null : {});
    const isReattach = Boolean(reattachOpts && !isSteer && !reattachOpts.attachments && !reattachOpts.fromComposer);
    const docsSnap = own ? own.docs || [] : isReattach ? [] : attachedDocs;
    const img = own ? own.image || "" : isReattach ? "" : attachUrl;
    const text = isReattach
      ? String(reattachOpts.userText || "")
      : (overrideText !== undefined ? overrideText : input).trim();
    if (!isReattach && !text && !img && docsSnap.length === 0) return;

    if (!isReattach && text.startsWith("/")) {
      const cmd = text.split(/\s+/)[0].slice(1).toLowerCase();
      const rest = text.slice(cmd.length + 1).trim();
      if (runBuiltinSlashCommand(cmd, rest)) {
        setInput("");
        setSlashOpen(false);
        return;
      }
    }

    if (!isReattach && !isSteer && (streaming || streamingRef?.current)) return;

    if (!isReattach && !isSteer && (compactingRef?.current || modelLoadingRef?.current) && enqueuePromptRef?.current) {
      // Düzenlenen mesaj sunucudan silindi; ekranda eski hâli kalmasın.
      if (Array.isArray(baseMessages)) setMessages(baseMessages);
      if (own) await enqueuePromptRef.current(text, own);
      else await enqueuePromptRef.current(text);
      return;
    }

    const myGen = ++streamGenRef.current;
    if (streamingRef) streamingRef.current = true;
    const currentSid = activeSessionRef ? activeSessionRef.current : sessionId;
    let sid = isReattach ? reattachOpts.sid || currentSid : currentSid;
    if (!sid) {
      try {
        const s = await api("/api/sessions", {
          method: "POST",
        });
        if (
          streamGenRef.current !== myGen ||
          (activeSessionRef && activeSessionRef.current !== currentSid)
        ) {
          if (streamGenRef.current === myGen && streamingRef) streamingRef.current = false;
          return;
        }
        sid = s.id;
        activeSessionRef.current = sid;
        setSessionId(sid);
        try {
          localStorage.setItem("minus-last-session", sid);
        } catch {}
        setSessionCtxById((prev) => ({ ...prev, [sid]: 0 }));
        loadSessions();
        setTimeout(() => loadSessions(), 450);
      } catch (e) {
        if (streamGenRef.current === myGen && streamingRef) streamingRef.current = false;
        toast(`Sohbet açılamadı: ${e.message}`, "err");
        return;
      }
    } else if (setSessions) {
      const nowTs = Date.now();
      setSessions((prev) => prev.map((s) => (s.id === sid ? { ...s, updated_at_ms: nowTs } : s)));
    }

    const cmds = status?.active?.commands || {};
    let prompt = text;
    if (!isReattach && text.startsWith("/")) {
      const cmd = text.split(/\s+/)[0].slice(1).toLowerCase();
      const rest = text.slice(cmd.length + 1).trim();
      const promptCmd = BUILTIN_SLASH_COMMANDS.find((c) => c.key === cmd && c.kind === "prompt");
      if (promptCmd?.prompt) {
        prompt = `${promptCmd.prompt}${rest ? "\n\n" + rest : ""}`;
      } else if (cmds[cmd]) {
        prompt = `${cmds[cmd]}${rest ? "\n\n" + rest : ""}`;
      }
    }
    if (docsSnap.length > 0) {
      const prefix = docsSnap
        .map((d) => `[Ekli Belge: ${d.filename}]\n${d.text}`)
        .join("\n\n");
      prompt = `${prefix}\n\n${prompt || "Bu dosyaları incele ve özetle."}`;
    }

    const startingList = Array.isArray(baseMessages) ? baseMessages : messages;
    const assistantTurnIndex = startingList.filter((m) => m.role === "assistant").length;

    const startTs = isReattach ? Number(reattachOpts.startTs || Date.now()) : Date.now();
    const startStrataLastId = turnRef.current?.lastStrataId ?? null;
    let turnMeta = { startTs };
    if (isReattach) {
      setMessages([
        ...startingList,
        { role: "assistant", blocks: [], live: true, meta: { startTs } },
      ]);
    } else {
      const displayUser =
        docsSnap.length > 0
          ? `${text || "Ekli dosyaları incele."}\n\n${docsSnap.map((d) => `📎 ${d.filename} (${d.chars} krk)`).join(" · ")}`
          : text || "[Görsel]";
      const appendedMsgs = [
        // `sent`: ekranda görünen etiket değil, gerçekten gönderilen parçalar.
        { role: "user", content: displayUser, image: img, sent: { text, docs: docsSnap, image: img } },
        { role: "assistant", blocks: [], live: true, meta: { startTs } },
      ];
      if (Array.isArray(baseMessages)) {
        setMessages([...baseMessages, ...appendedMsgs]);
      } else {
        setMessages((prev) => [...prev, ...appendedMsgs]);
      }
      if (!own) {
        setInput("");
        setAttachUrl("");
        setAttachedDocs([]);
        setAtOpen(false);
        setSlashOpen(false);
      }
    }

    resetTurnMetrics();
    setLatestCheckpoint?.(null);
    setStreaming(true);
    atBottomRef.current = true;
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    let reattachNoStream = false;
    let accepted = isReattach;
    let applyEventBatch = null;

    /** Kuyruktan alınmış ama gönderilemeyecek mesajı sahibinin kuyruğuna geri koyar. */
    const requeue = (content) =>
      api(`/api/queue/${encodeURIComponent(sid)}`, { method: "POST", body: JSON.stringify({ content }) })
        .then((r) => {
          if (r?.id && activeSessionRef.current === sid) setQueuedItems((prev) => [...prev, { id: r.id, content }]);
        })
        .catch((e) => toast(`Mesaj sıraya geri konamadı: ${e.message}`, "err"));

    /** Sunucunun almadığı mesajı kaybetmez: kutu boşsa kutuya, değilse kuyruğa döner. */
    const giveBack = () => {
      const boxIsFree = fromComposer || Array.isArray(baseMessages);
      if (!boxIsFree || activeSessionRef.current !== sid) {
        requeue(prompt);
        return;
      }
      setInput((draft) => (draft.trim() ? `${text}\n${draft}` : text));
      setAttachedDocs((now) => [...docsSnap, ...now.filter((d) => !docsSnap.includes(d))]);
      if (img) setAttachUrl((now) => now || img);
    };

    const finishTurn = async () => {
      applyEventBatch?.dispose?.();
      const endNow = Date.now();
      const tNow = turnRef.current;
      if (!turnMeta.durMs && turnMeta.startTs) {
        turnMeta.durMs = endNow - turnMeta.startTs;
      }
      if (!turnMeta.writeMs && turnMeta.firstTokenTs) {
        turnMeta.writeMs = endNow - turnMeta.firstTokenTs;
      }
      if (!turnMeta.readMs && turnMeta.firstTokenTs && turnMeta.startTs) {
        turnMeta.readMs = turnMeta.firstTokenTs - turnMeta.startTs;
      }
      if (!turnMeta.saat) {
        turnMeta.saat = new Date().toLocaleTimeString("tr-TR", {
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
        });
      }
      if (!turnMeta.measuredReadSpeed && tNow.readSpeed > 0 && tNow.readSpeed < 50000) {
        turnMeta.measuredReadSpeed = tNow.readSpeed;
      }
      if (!turnMeta.measuredWriteSpeed && tNow.writeSpeed > 0 && tNow.writeSpeed < 20000) {
        turnMeta.measuredWriteSpeed = tNow.writeSpeed;
      }
      if (!turnMeta.status) {
        turnMeta.status = "Tamamlandı";
      }
      // Yalnızca token_usage ile Strata hızı gelmediyse /api/slots?fresh=1 yedeğine bak.
      const isSteeringNow = Boolean(pendingSteerRef.current && pendingSteerRef.current.sid === sid);
      const isCancelledNow = turnMeta.status === "İptal";
      if (!reattachNoStream && !isSteeringNow && !isCancelledNow && (!turnMeta.readFromStrata || !turnMeta.writeFromStrata)) {
        try {
          let sd = null;
          for (let attempt = 0; attempt < 6; attempt++) {
            sd = await api("/api/slots?fresh=1");
            const newId = sd?.strata_last?.id ?? null;
            const idChanged = startStrataLastId === null || (newId !== null && newId !== startStrataLastId);
            if (!sd?.is_processing && idChanged) break;
            await new Promise((r) => setTimeout(r, 150));
          }
          const sl = sd?.strata_last;
          if (sl?.id !== undefined && sl?.id !== null) {
            turnRef.current.lastStrataId = sl.id;
          }
          const exactRead = Number(sl?.prefill_tok_s || 0);
          const exactWrite = Number(sl?.decode_tok_s || 0);
          if (!turnMeta.readFromStrata && exactRead > 0 && exactRead < 50000) {
            turnMeta.measuredReadSpeed = exactRead;
            turnMeta.readFromStrata = true;
          }
          if (!turnMeta.writeFromStrata && exactWrite > 0 && exactWrite < 20000) {
            turnMeta.measuredWriteSpeed = exactWrite;
            turnMeta.writeFromStrata = true;
          }
        } catch {
          /* yoksay */
        }
      }
      const isCurrentGen = activeSessionRef.current === sid && streamGenRef.current === myGen;
      if (!reattachNoStream && isCurrentGen && (turnMeta.durMs > 0 || turnMeta.contextLen > 0 || turnMeta.inputTokens > 0)) {
        api(`/api/sessions/${encodeURIComponent(sid)}/metrics`, {
          method: "POST",
          body: JSON.stringify({ turn_index: assistantTurnIndex, meta: turnMeta }),
        }).catch(() => {});
      }
      if (isCurrentGen) {
        setMessages((prev) => {
          const copy = [...prev];
          if (reattachNoStream) {
            const last = copy[copy.length - 1];
            if (last && last.role === "assistant" && last.live && (!last.blocks || last.blocks.length === 0)) {
              copy.pop();
            }
            return copy;
          }
          if (copy.length) {
            const last = {
              ...copy[copy.length - 1],
              live: false,
              meta: { ...copy[copy.length - 1].meta, ...turnMeta },
            };
            // Yarım kalan tool varsa işaretle
            if (last.blocks) {
              last.blocks = settleToolBlocks(dropPendingCompaction(last.blocks));
            }
            copy[copy.length - 1] = last;
          }
          return copy;
        });
        if (pendingSteerRef.current && pendingSteerRef.current.sid === sid) {
          const nextSteer = pendingSteerRef.current;
          pendingSteerRef.current = null;
          abortRef.current = null;
          toast("Süren yanıt durduruldu, mesajın gönderiliyor.");
          const dispatchSteer = () => {
            if (activeSessionRef.current === sid && streamGenRef.current === myGen) {
              if (streamingRef) streamingRef.current = false;
              sendMessageRef?.current?.(nextSteer.content, undefined, { steer: true, fromComposer: nextSteer.fromComposer });
            } else {
              if (streamingRef) streamingRef.current = false;
              setStreaming(false);
            }
          };
          if (typeof requestAnimationFrame === "function") {
            requestAnimationFrame(() => setTimeout(dispatchSteer, 50));
          } else {
            setTimeout(dispatchSteer, 50);
          }
          return;
        }
        if (streamingRef) streamingRef.current = false;
        setStreaming(false);
        abortRef.current = null;
        // Hatalı turda kuyruk bekler; yoksa model kapalıyken bütün mesajlar tek tek harcanırdı.
        if (!reattachNoStream && turnMeta.status !== "İptal" && turnMeta.status !== "Hata") {
          api(`/api/queue/${encodeURIComponent(sid)}/pop`, { method: "POST" })
            .then((qRes) => {
              const nextContent = qRes?.item?.content;
              if (activeSessionRef.current !== sid || streamGenRef.current !== myGen) {
                if (nextContent) requeue(nextContent);
                return;
              }
              if (nextContent) {
                setQueuedItems((prev) => prev.filter((it) => it.id !== qRes.item.id));
                toast("Sıradaki mesaj gönderiliyor.");
                setTimeout(() => {
                  if (activeSessionRef.current === sid && !streamingRef?.current) {
                    sendMessageRef?.current?.(nextContent);
                  } else {
                    requeue(nextContent);
                  }
                }, 250);
              } else {
                setQueuedItems([]);
              }
            })
            .catch(() => {});
        }
      } else if (abortRef.current === ctrl) {
        // Akış devam ederken oturum değiştirildiyse streamingRef kalıcı kilitli kalmamalı (P0-19)
        abortRef.current = null;
        if (streamingRef) streamingRef.current = false;
        setStreaming(false);
      }
      loadSessions();
      refreshCheckpoint(sid, myGen);
    };

    try {
      const resp = isReattach
        ? await fetch(`/api/sessions/${encodeURIComponent(sid)}/stream`, {
            method: "GET",
            headers: getAuthHeaders(),
            signal: ctrl.signal,
          })
        : await fetch(`/api/sessions/${encodeURIComponent(sid)}/send`, {
            method: "POST",
            headers: { "Content-Type": "application/json", ...getAuthHeaders() },
            signal: ctrl.signal,
            body: JSON.stringify({
              content: prompt,
              image_data_url: img || undefined,
              reasoning_effort: effort,
            }),
          });
      if (isReattach && resp.status === 204) {
        reattachNoStream = true;
        return;
      }
      if (!resp.ok) {
        const err = await resp.json().catch(() => ({}));
        throw new Error(err.error || `HTTP ${resp.status}`);
      }
      accepted = true;
      if (!resp.body) {
        throw new Error("Akış gövdesi alınamadı");
      }
      const reader = resp.body.getReader();
      applyEventBatch = createApplyEventBatch({
        sid, isReattach, startTs, turnMeta, turnRef, autoSpeakRef, setMessages,
        setSessionCtxById, setBrowserOpen, setBrowserRefreshTick, setTodos,
        activeSessionRef, streamGenRef, expectedGen: myGen,
      });
      await readSseStream(reader, applyEventBatch);
    } catch (e) {
      if (e.name === "AbortError") {
        turnMeta.status = "İptal";
      } else {
        turnMeta.status = "Hata";
        if (!accepted) giveBack();
      }
      if (turnMeta.status === "Hata" && activeSessionRef.current === sid && streamGenRef.current === myGen) {
        setMessages((prev) => {
          if (!prev.length) return prev;
          const copy = [...prev];
          const last = { ...copy[copy.length - 1] };
          last.blocks = appendBlock(
            last.blocks || [],
            "text",
            `\n\n**Bağlantı hatası:** ${e.message}`
          );
          copy[copy.length - 1] = last;
          return copy;
        });
      }
    } finally {
      await finishTurn();
    }
  };

  const stopStream = ({ keepStreamingVisual = false } = {}) => {
    const sid = activeSessionRef.current || sessionId;
    const stopPromise = sid
      ? api(`/api/sessions/${encodeURIComponent(sid)}/stop`, {
          method: "POST",
        }).catch((e) => toast(`Model durdurulamadı, arkada yazmayı sürdürüyor olabilir: ${e.message}`, "err"))
      : Promise.resolve();
    abortRef.current?.abort();
    if (!keepStreamingVisual) {
      if (streamingRef) streamingRef.current = false;
      setStreaming(false);
    }
    return stopPromise;
  };

  const steerMessage = async (text, queuedItemId = null) => {
    const clean = String(text ?? "").trim();
    if (!clean) return;
    const sid = activeSessionRef.current || sessionId;
    const fromComposer = queuedItemId === null || queuedItemId === undefined;
    if (queuedItemId !== null && queuedItemId !== undefined) {
      setQueuedItems((prev) => prev.filter((it) => it.id !== queuedItemId));
      if (sid) {
        // Sıradan çıkmadan gönderilirse aynı mesaj iki kez gider.
        try {
          await api(`/api/queue/${encodeURIComponent(sid)}/${encodeURIComponent(queuedItemId)}`, { method: "DELETE" });
        } catch (e) {
          toast(`Mesaj sıradan alınamadı, sırası gelince gidecek: ${e.message}`, "err");
          if (activeSessionRef.current === sid) setQueuedItems((prev) => (prev.some((it) => it.id === queuedItemId) ? prev : [{ id: queuedItemId, content: clean }, ...prev]));
          return;
        }
      }
    } else {
      setInput("");
    }
    if (!streaming && !streamingRef?.current) {
      sendMessageRef?.current?.(clean, undefined, fromComposer ? { fromComposer } : null);
      return;
    }
    if (!abortRef.current) {
      if (streamingRef) streamingRef.current = false;
      sendMessageRef?.current?.(clean, undefined, { steer: true, fromComposer });
      return;
    }
    if (sid) {
      const alreadyPending = pendingSteerRef.current && pendingSteerRef.current.sid === sid;
      pendingSteerRef.current = { sid, content: clean, fromComposer };
      if (alreadyPending) return;
    }
    await stopStream({ keepStreamingVisual: true });
  };

  return { sendMessage, stopStream, steerMessage };
}