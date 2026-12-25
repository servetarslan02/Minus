import { useRef } from "react";
import { api, getAuthHeaders } from "../api.js";
import { appendBlock } from "../utils/chatHelpers.js";
import { readSseStream } from "../utils/sseReader.js";
import { createApplyEventBatch } from "../utils/sseEventBatch.js";
import { BUILTIN_SLASH_COMMANDS } from "../utils/appConstants.js";

export function useChatStream({
  status, flavor,
  input, setInput, attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
  streaming, setStreaming, sessionId, setSessionId,
  messages, setMessages, setTokenMeta, setSessionCtxById, setQueuedItems,
  setBrowserOpen, setBrowserRefreshTick, setSlashOpen, setAtOpen,
  setTodos, setTodoOpen,
  webEnabled, effort, workDir,
  abortRef, streamingRef, activeSessionRef, atBottomRef, autoSpeakRef, turnRef, inputRef, sendMessageRef,
  resetTurnMetrics, loadSessions, toast, runBuiltinSlashCommand,
}) {
  const pendingSteerRef = useRef(null);

  const sendMessage = async (overrideText, baseMessages, reattachOpts = null) => {
    const isReattach = Boolean(reattachOpts);
    if (!isReattach && (streaming || streamingRef?.current)) return;
    const text = isReattach
      ? String(reattachOpts.userText || "")
      : (overrideText !== undefined ? overrideText : input).trim();
    if (!isReattach && !text && !attachUrl && attachedDocs.length === 0) return;

    if (!isReattach && text.startsWith("/")) {
      const cmd = text.split(/\s+/)[0].slice(1).toLowerCase();
      const rest = text.slice(cmd.length + 1).trim();
      if (runBuiltinSlashCommand(cmd, rest)) {
        setInput("");
        setSlashOpen(false);
        if (inputRef.current) inputRef.current.style.height = "auto";
        return;
      }
    }

    if (streamingRef) streamingRef.current = true;
    let sid = isReattach ? reattachOpts.sid || sessionId : sessionId;
    if (!sid) {
      try {
        const s = await api("/api/sessions", {
          method: "POST",
          body: JSON.stringify({ working_dir: workDir }),
        });
        sid = s.id;
        activeSessionRef.current = sid;
        setSessionId(sid);
        try {
          localStorage.setItem("minus-last-session", sid);
        } catch {}
        setSessionCtxById((prev) => ({ ...prev, [sid]: 0 }));
      } catch (e) {
        if (streamingRef) streamingRef.current = false;
        toast(`Oturum açılamadı: ${e.message}`, "err");
        return;
      }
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
    const docsSnap = isReattach ? [] : attachedDocs;
    if (docsSnap.length > 0) {
      const prefix = docsSnap
        .map((d) => `[Ekli Belge: ${d.filename}]\n${d.text}`)
        .join("\n\n");
      prompt = `${prefix}\n\n${prompt || "Bu dosyaları incele ve özetle."}`;
    }

    const startingList = Array.isArray(baseMessages) ? baseMessages : messages;
    const assistantTurnIndex = startingList.filter((m) => m.role === "assistant").length;

    const img = isReattach ? "" : attachUrl;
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
      setMessages([
        ...startingList,
        { role: "user", content: displayUser, image: img },
        { role: "assistant", blocks: [], live: true, meta: { startTs } },
      ]);
      setInput("");
      setAttachUrl("");
      setAttachedDocs([]);
      setAtOpen(false);
      setSlashOpen(false);
      if (inputRef.current) inputRef.current.style.height = "auto";
    }

    resetTurnMetrics();
    setStreaming(true);
    atBottomRef.current = true;
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    let reattachNoStream = false;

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
              flavor: flavor || undefined,
              working_dir: workDir || undefined,
              reasoning_effort: effort,
              web_enabled: webEnabled,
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
      if (!resp.body) {
        throw new Error("Akış gövdesi alınamadı");
      }
      const reader = resp.body.getReader();
      const applyEventBatch = createApplyEventBatch({
        sid, isReattach, startTs, turnMeta, turnRef, autoSpeakRef, setMessages, setTokenMeta,
        setSessionCtxById, setBrowserOpen, setBrowserRefreshTick, setTodos, setTodoOpen,
      });
      await readSseStream(reader, applyEventBatch);
    } catch (e) {
      if (e.name !== "AbortError" && activeSessionRef.current === sid) {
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
      if (!turnMeta.measuredReadSpeed) {
        let fr = tNow.readSpeed || 0;
        if (!tNow.readFromLogMetrics && tNow.metricsStart && tNow.metricsLast) {
          const dpTok = tNow.metricsLast.pTok - tNow.metricsStart.pTok;
          const dpSec = tNow.metricsLast.pSec - tNow.metricsStart.pSec;
          if (dpTok > 0 && dpSec >= 0.05) {
            const rSpd = dpTok / dpSec;
            if (rSpd > 0 && rSpd < 50000) fr = rSpd;
          }
        }
        if (fr > 0 && fr < 50000) turnMeta.measuredReadSpeed = fr;
      }
      if (!turnMeta.measuredWriteSpeed) {
        let fw = tNow.writeSpeed || 0;
        if (!tNow.writeFromLogMetrics && tNow.metricsStart && tNow.metricsLast) {
          const dgTok = tNow.metricsLast.gTok - tNow.metricsStart.gTok;
          const dgSec = tNow.metricsLast.gSec - tNow.metricsStart.gSec;
          if (dgTok > 0 && dgSec >= 0.05) {
            const wSpd = dgTok / dgSec;
            if (wSpd > 0 && wSpd < 2000) fw = wSpd;
          }
        }
        if (fw > 0 && fw < 2000) turnMeta.measuredWriteSpeed = fw;
      }
      if (!turnMeta.status) {
        turnMeta.status = "Tamamlandı";
      }
      // Akış bittiği anda önbelleği atlayarak (?fresh=1) Strata'nın bu tura ait kesinleşmiş `last` değerini birebir oku.
      const isSteeringNow = Boolean(pendingSteerRef.current && pendingSteerRef.current.sid === sid);
      if (!isSteeringNow) {
        try {
          let sd = null;
          for (let attempt = 0; attempt < 5; attempt++) {
            const sr = await fetch("/api/slots?fresh=1", { headers: getAuthHeaders() });
            if (!sr.ok) break;
            sd = await sr.json();
            const newId = sd?.strata_last?.id ?? null;
            const idChanged = startStrataLastId === null || (newId !== null && newId !== startStrataLastId);
            if (!sd?.is_processing && idChanged) break;
            await new Promise((r) => setTimeout(r, 150));
          }
          const sl = sd?.strata_last;
          if (sl?.id !== undefined && sl?.id !== null) {
            turnRef.current.lastStrataId = sl.id;
          }
          const exactRead = Number(sl?.prefill_tok_s || sd?.log_metrics?.read_tps || 0);
          const exactWrite = Number(sl?.decode_tok_s || sd?.log_metrics?.write_tps || 0);
          if (exactRead > 0 && exactRead < 50000) {
            turnMeta.measuredReadSpeed = exactRead;
          }
          if (exactWrite > 0 && exactWrite < 2000) {
            turnMeta.measuredWriteSpeed = exactWrite;
          }
        } catch {
          /* yoksay */
        }
      }
      if (!reattachNoStream && (turnMeta.durMs > 0 || turnMeta.contextLen > 0 || turnMeta.inputTokens > 0)) {
        api(`/api/sessions/${encodeURIComponent(sid)}/metrics`, {
          method: "POST",
          body: JSON.stringify({ turn_index: assistantTurnIndex, meta: turnMeta }),
        }).catch(() => {});
      }
      if (activeSessionRef.current === sid) {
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
              meta: { ...(copy[copy.length - 1].meta || {}), ...turnMeta },
            };
            // Yarım kalan tool varsa işaretle
            if (last.blocks) {
              last.blocks = last.blocks.map((b) =>
                b.type === "tool" && b.partial ? { ...b, partial: false } : b
              );
            }
            copy[copy.length - 1] = last;
          }
          return copy;
        });
        if (streamingRef) streamingRef.current = false;
        setStreaming(false);
        abortRef.current = null;
        if (pendingSteerRef.current && pendingSteerRef.current.sid === sid) {
          const nextSteer = pendingSteerRef.current;
          pendingSteerRef.current = null;
          toast("Mesaj hemen yönlendiriliyor…");
          setTimeout(() => {
            if (activeSessionRef.current === sid) {
              sendMessageRef?.current?.(nextSteer.content);
            }
          }, 180);
        } else if (turnMeta.status !== "İptal") {
          api(`/api/queue/${encodeURIComponent(sid)}/pop`, { method: "POST" })
            .then((qRes) => {
              if (activeSessionRef.current !== sid) return;
              const nextContent = qRes?.item?.content;
              if (nextContent) {
                setQueuedItems((prev) => prev.filter((it) => it.id !== qRes.item.id));
                toast("Kuyruktaki sonraki mesaj otomatik gönderiliyor…");
                setTimeout(() => {
                  if (activeSessionRef.current === sid) {
                    sendMessageRef?.current?.(nextContent);
                  }
                }, 250);
              } else {
                setQueuedItems([]);
              }
            })
            .catch(() => {});
        }
      }
      loadSessions();
    }
  };

  const stopStream = () => {
    abortRef.current?.abort();
    const sid = activeSessionRef.current || sessionId;
    if (sid)
      api(`/api/sessions/${encodeURIComponent(sid)}/stop`, {
        method: "POST",
      }).catch(() => {});
  };

  const steerMessage = (text, queuedItemId = null) => {
    const clean = String(text ?? "").trim();
    if (!clean) return;
    const sid = activeSessionRef.current || sessionId;
    if (queuedItemId !== null && queuedItemId !== undefined) {
      setQueuedItems((prev) => prev.filter((it) => it.id !== queuedItemId));
      if (sid) {
        api(`/api/queue/${encodeURIComponent(sid)}/${encodeURIComponent(queuedItemId)}`, {
          method: "DELETE",
        }).catch(() => {});
      }
    } else {
      setInput("");
      if (inputRef.current) inputRef.current.style.height = "auto";
    }
    if (!streaming && !streamingRef?.current) {
      sendMessageRef?.current?.(clean);
      return;
    }
    if (sid) {
      pendingSteerRef.current = { sid, content: clean };
    }
    stopStream();
  };

  return { sendMessage, stopStream, steerMessage };
}