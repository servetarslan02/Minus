import { appendBlock, dropPendingCompaction, mendText, setCompactionBlock, upsertToolBlock } from "./chatHelpers.js";

export function createApplyEventBatch({
  sid, isReattach, startTs, turnMeta, turnRef, autoSpeakRef, setMessages, setTokenMeta,
  setSessionCtxById, setBrowserOpen, setBrowserRefreshTick, setTodos,
  activeSessionRef, streamGenRef, expectedGen,
}) {
  let ttsBuf = "";
  let serverTtsSeen = false;
  let disposed = false;
  const bargeInCtrl = typeof AbortController !== "undefined" ? new AbortController() : null;

  const isStale = () => {
    if (disposed) return true;
    if (activeSessionRef && activeSessionRef.current !== sid) return true;
    if (streamGenRef && expectedGen !== undefined && streamGenRef.current !== expectedGen) return true;
    return false;
  };

  const speakSentence = (raw) => {
    const clean = String(raw || "")
      .replace(/```[\s\S]*?```/g, " ")
      .replace(/[`*_#>[\]()]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
    if (!clean || clean.length < 2) return;
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      const u = new SpeechSynthesisUtterance(clean);
      u.lang = "tr-TR";
      window.speechSynthesis.speak(u);
      window.dispatchEvent(new CustomEvent("minus:tts-state", { detail: { speaking: true, sentence: clean } }));
    }
  };
  if (typeof window !== "undefined") {
    const onBargeIn = () => {
      ttsBuf = "";
      try { window.speechSynthesis?.cancel(); } catch {}
    };
    window.addEventListener(
      "minus:tts-barge-in",
      onBargeIn,
      bargeInCtrl ? { signal: bargeInCtrl.signal } : undefined
    );
  }

  const dispose = () => {
    disposed = true;
    ttsBuf = "";
    bargeInCtrl?.abort();
  };

  const applyEventBatch = (eventsToApply) => {
    if (!eventsToApply.length || isStale()) return;
    let nextTokenMeta = null;
    let nextCtxLen = 0;

    // Yan etkileri ve turnMeta/nextTokenMeta/nextCtxLen güncellemelerini setMessages updater'ı dışında çalıştır
    let sawBrowserEvent = false;
    let latestTodos = null;
    for (const ev of eventsToApply) {
      const t = ev.type || "";
      if (t === "agent_choice" || t === "message_chunk") {
        turnRef.current.decoded += 1;
        if (!turnMeta.firstTokenTs) turnMeta.firstTokenTs = Date.now();
        if (autoSpeakRef?.current && !serverTtsSeen && ev.content) {
          ttsBuf += ev.content;
          const m = ttsBuf.match(/^([\s\S]*?[.!?…\n])(?:\s|$)([\s\S]*)$/);
          if (m && m[1].trim().length >= 8) {
            speakSentence(m[1]);
            ttsBuf = m[2] || "";
          }
        }
      } else if (t === "agent_choice_reasoning" || t === "reasoning") {
        turnRef.current.reasonTokens += 1;
        if (!turnMeta.firstTokenTs) turnMeta.firstTokenTs = Date.now();
      } else if (t === "browser_event") {
        sawBrowserEvent = true;
      } else if (t === "todos_updated" && Array.isArray(ev.todos)) {
        if (!ev.session_id || !sid || ev.session_id === sid) {
          latestTodos = ev.todos;
        }
      } else if (t === "tts_sentence") {
        serverTtsSeen = true;
        ttsBuf = "";
        if (autoSpeakRef?.current && ev.sentence) {
          speakSentence(ev.sentence);
        }
      } else if (t === "done") {
        if (autoSpeakRef?.current && !serverTtsSeen && ttsBuf.trim()) {
          speakSentence(ttsBuf);
        }
        ttsBuf = "";
      } else if (t === "stream_started") {
        const st = isReattach ? startTs : Date.now();
        turnMeta.startTs = st;
        nextTokenMeta = "";
      } else if (t === "engine_restarting") {
        nextTokenMeta = "Model motoru yeniden başlatılıyor…";
      } else if (t === "context_compacting") {
        nextTokenMeta = "Context özetleniyor…";
      } else if (t === "mcp_init_started") {
        nextTokenMeta = "Araçlar yükleniyor…";
      } else if (t === "stream_stopped") {
        if (autoSpeakRef?.current && !serverTtsSeen && ttsBuf.trim()) {
          speakSentence(ttsBuf);
        }
        ttsBuf = "";
        const now = Date.now();
        const st = turnMeta.startTs || now;
        const ft = turnMeta.firstTokenTs || 0;
        const durMs = now - st;
        const writeMs = ft ? now - ft : 0;
        const readMs = ft ? ft - st : 0;
        const saat = new Date().toLocaleTimeString("tr-TR", {
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
        });
        const tNow = turnRef.current;
        const finalReadSpeed = tNow.readSpeed || 0;
        const finalWriteSpeed = tNow.writeSpeed || 0;
        Object.assign(turnMeta, {
          durMs,
          writeMs,
          readMs,
          saat,
          measuredReadSpeed: turnMeta.measuredReadSpeed > 0 ? turnMeta.measuredReadSpeed : finalReadSpeed,
          measuredWriteSpeed: turnMeta.measuredWriteSpeed > 0 ? turnMeta.measuredWriteSpeed : finalWriteSpeed,
          status: ev.reason === "user_cancelled" ? "İptal" : "Tamamlandı",
        });
        nextTokenMeta = ev.reason === "user_cancelled" ? "İptal edildi" : "Tamamlandı";
      } else if (t === "token_usage") {
        const u = ev.usage || {};
        const lm = u.last_message || {};
        const ctxLen = u.context_length || u.input_tokens || 0;
        const uReadTps = Number(u.prompt_tps || 0);
        const uWriteTps = Number(u.decode_tps || 0);
        Object.assign(turnMeta, {
          inputTokens: u.input_tokens || 0,
          outputTokens: u.output_tokens || 0,
          contextLen: ctxLen,
          contextLimit: u.context_limit || 0,
          cachedInput: lm.cached_input_tokens || 0,
          ...(uReadTps > 0 ? { measuredReadSpeed: uReadTps, readFromStrata: true } : {}),
          ...(uWriteTps > 0 ? { measuredWriteSpeed: uWriteTps, writeFromStrata: true } : {}),
        });
        if (ctxLen > 0) nextCtxLen = ctxLen;
        nextTokenMeta = `${(u.input_tokens || 0).toLocaleString("tr-TR")} giriş · ${(u.output_tokens || 0).toLocaleString("tr-TR")} çıkış token`;
      } else if (t === "context_compacted") {
        const after = Number(ev.after_tokens || 0);
        if (after > 0) nextCtxLen = after;
        nextTokenMeta = "Context özetlendi, yanıt sürüyor…";
      } else if (t === "context_pruned") {
        const after = Number(ev.after_tokens || 0);
        if (after > 0) nextCtxLen = after;
        nextTokenMeta = "Eski araç çıktıları context'ten kaldırıldı, yanıt sürüyor…";
      }
    }
    if (sawBrowserEvent) {
      setBrowserOpen(true);
      setBrowserRefreshTick((n) => n + 1);
    }
    if (latestTodos !== null && setTodos) {
      setTodos(latestTodos);
    }

    const turnMetaSnapshot = { ...turnMeta };

    setMessages((prev) => {
      if (!prev.length || isStale()) return prev;
      const copy = [...prev];
      const last = { ...copy[copy.length - 1] };
      let blocks = last.blocks || [];
      let meta = { ...last.meta };

      for (const ev of eventsToApply) {
        const t = ev.type || "";
        if (t === "agent_choice" || t === "message_chunk") {
          const chunk = ev.content || "";
          blocks = appendBlock(blocks, "text", chunk);
          meta.liveContent = (meta.liveContent || 0) + 1;
          meta.firstTokenTs = meta.firstTokenTs || turnMetaSnapshot.firstTokenTs || Date.now();
        } else if (t === "answer_mended") {
          blocks = mendText(blocks, ev.from || "", ev.to || "");
        } else if (t === "agent_choice_reasoning" || t === "reasoning") {
          const chunk = ev.content || "";
          blocks = appendBlock(blocks, "reasoning", chunk);
          meta.liveReason = (meta.liveReason || 0) + 1;
          meta.firstTokenTs = meta.firstTokenTs || turnMetaSnapshot.firstTokenTs || Date.now();
        } else if (t === "partial_tool_call") {
          const tc = ev.tool_call || ev;
          const fn = tc.function || {};
          blocks = upsertToolBlock(blocks, {
            id: tc.id || ev.tool_call_id || "",
            name: fn.name || tc.name || "tool",
            argsDelta: fn.arguments || "",
            partial: true,
            done: false,
          });
        } else if (t === "tool_call") {
          const tc = ev.tool_call || ev;
          const fn = tc.function || {};
          const args =
            typeof fn.arguments === "string"
              ? fn.arguments
              : JSON.stringify(fn.arguments || {}, null, 2);
          blocks = upsertToolBlock(blocks, {
            id: tc.id || ev.tool_call_id || "",
            name: fn.name || tc.name || "tool",
            argsReplace: args,
            partial: false,
            done: false,
          });
        } else if (t === "tool_call_output") {
          const txt = typeof ev.output === "string" ? ev.output : ev.content || "";
          if (txt) {
            blocks = upsertToolBlock(blocks, {
              id: ev.tool_call_id || "",
              name: ev.name || ev.tool_name || "",
              resultDelta: txt,
            });
          }
        } else if (t === "tool_call_response" || t === "tool_result") {
          const raw = ev.response ?? ev.content ?? ev.output ?? "";
          const txt = typeof raw === "string" ? raw : JSON.stringify(raw, null, 2);
          blocks = upsertToolBlock(blocks, {
            id: ev.tool_call_id || ev.id || "",
            name: ev.name || ev.tool_name || "tool",
            result: txt.slice(0, 4000),
            stdout: ev.stdout !== undefined ? String(ev.stdout).slice(0, 4000) : undefined,
            stderr: ev.stderr !== undefined ? String(ev.stderr).slice(0, 4000) : undefined,
            exitCode: ev.exit_code !== undefined ? ev.exit_code : undefined,
            isError: ev.is_error !== undefined ? !!ev.is_error : undefined,
            aborted: ev.stopped || undefined,
            durationMs: ev.duration_ms !== undefined ? ev.duration_ms : undefined,
            cached: ev.cached !== undefined ? !!ev.cached : undefined,
            offloadedPath: ev.offloaded_path || "",
            fileChanges: Array.isArray(ev.file_changes) ? ev.file_changes : undefined,
            done: true,
            partial: false,
          });
        } else if (t === "stream_started") {
          meta.startTs = turnMetaSnapshot.startTs;
        } else if (t === "stream_stopped") {
          meta = { ...meta, ...turnMetaSnapshot, reviewing: false };
          blocks = dropPendingCompaction(blocks);
        } else if (t === "error") {
          blocks = appendBlock(
            blocks,
            "text",
            `\n\n**Hata:** ${ev.error || ev.message || ""}`
          );
        } else if (t === "token_usage") {
          meta = { ...meta, ...turnMetaSnapshot };
        } else if (t === "self_review") {
          meta = { ...meta, reviewing: ev.phase === "started" };
        } else if (t === "verification_result") {
          meta = {
            ...meta,
            verification: {
              passed: Boolean(ev.passed),
              checked: Number(ev.checked || 0),
              failed: Number(ev.failed || 0),
              unchecked: Number(ev.unchecked || 0),
              attempt: Number(ev.attempt || 1),
              details: Array.isArray(ev.details) ? ev.details : [],
            },
          };
        } else if (t === "context_compacting") {
          blocks = setCompactionBlock(blocks, { pending: true });
        } else if (t === "context_compacted") {
          blocks = setCompactionBlock(blocks, {
            reason: ev.reason || "auto",
            source: ev.source || "",
            before: Number(ev.before_tokens || 0),
            after: Number(ev.after_tokens || 0),
          });
        }
      }

      copy[copy.length - 1] = { ...last, blocks, meta };
      return copy;
    });

    if (nextCtxLen > 0) {
      setSessionCtxById((sPrev) => ({ ...sPrev, [sid]: nextCtxLen }));
    }
    if (nextTokenMeta !== null) {
      setTokenMeta(nextTokenMeta);
    }
  };

  applyEventBatch.dispose = dispose;
  applyEventBatch.cleanup = dispose;
  return applyEventBatch;
}
