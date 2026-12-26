import { appendBlock, upsertToolBlock } from "./chatHelpers.js";

export function createApplyEventBatch({
  sid, isReattach, startTs, turnMeta, turnRef, autoSpeakRef, setMessages, setTokenMeta,
  setSessionCtxById, setBrowserOpen, setBrowserRefreshTick, setTodos, setTodoOpen,
}) {
  const applyEventBatch = (eventsToApply) => {
    if (!eventsToApply.length) return;
    let nextTokenMeta = null;
    let nextCtxLen = 0;

    // Yan etkileri setMessages updater'ı dışında çalıştır (React StrictMode'da çift çalışmayı önler)
    let sawBrowserEvent = false;
    let latestTodos = null;
    for (const ev of eventsToApply) {
      const t = ev.type || "";
      if (t === "agent_choice" || t === "message_chunk") {
        turnRef.current.decoded += 1;
      } else if (t === "agent_choice_reasoning" || t === "reasoning") {
        turnRef.current.reasonTokens += 1;
      } else if (t === "browser_event") {
        sawBrowserEvent = true;
      } else if (t === "todos_updated" && Array.isArray(ev.todos)) {
        if (!ev.session_id || !sid || ev.session_id === sid) {
          latestTodos = ev.todos;
        }
      } else if (t === "tts_sentence") {
        if (autoSpeakRef.current && ev.sentence && typeof window !== "undefined" && "speechSynthesis" in window) {
          const u = new SpeechSynthesisUtterance(ev.sentence);
          u.lang = "tr-TR";
          window.speechSynthesis.speak(u);
        }
      }
    }
    if (sawBrowserEvent) {
      setBrowserOpen(true);
      setBrowserRefreshTick((n) => n + 1);
    }
    if (latestTodos !== null && setTodos) {
      setTodos(latestTodos);
      if (latestTodos.length > 0 && setTodoOpen) setTodoOpen(true);
    }

    setMessages((prev) => {
      if (!prev.length) return prev;
      const copy = [...prev];
      const last = { ...copy[copy.length - 1] };
      let blocks = last.blocks || [];
      let meta = { ...(last.meta || {}) };

      for (const ev of eventsToApply) {
        const t = ev.type || "";
        if (t === "agent_choice" || t === "message_chunk") {
          const chunk = ev.content || "";
          blocks = appendBlock(blocks, "text", chunk);
          meta.liveContent = (meta.liveContent || 0) + 1;
          const ft = meta.firstTokenTs || Date.now();
          meta.firstTokenTs = ft;
          turnMeta.firstTokenTs = turnMeta.firstTokenTs || ft;
        } else if (t === "agent_choice_reasoning" || t === "reasoning") {
          const chunk = ev.content || "";
          blocks = appendBlock(blocks, "reasoning", chunk);
          meta.liveReason = (meta.liveReason || 0) + 1;
          const ft = meta.firstTokenTs || Date.now();
          meta.firstTokenTs = ft;
          turnMeta.firstTokenTs = turnMeta.firstTokenTs || ft;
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
            durationMs: ev.duration_ms !== undefined ? ev.duration_ms : undefined,
            cached: ev.cached !== undefined ? !!ev.cached : undefined,
            offloadedPath: ev.offloaded_path || "",
            done: true,
            partial: false,
          });
        } else if (t === "stream_started") {
          const st = isReattach ? startTs : Date.now();
          meta.startTs = st;
          turnMeta.startTs = st;
          nextTokenMeta = "Yanıt üretiliyor…";
        } else if (t === "mcp_init_started") {
          nextTokenMeta = "Araçlar yükleniyor…";
        } else if (t === "stream_stopped") {
          const now = Date.now();
          const st = meta.startTs || turnMeta.startTs || now;
          const ft = meta.firstTokenTs || turnMeta.firstTokenTs || 0;
          const durMs = now - st;
          const writeMs = ft ? now - ft : 0;
          const readMs = ft ? ft - st : 0;
          const saat = new Date().toLocaleTimeString("tr-TR", {
            hour: "2-digit",
            minute: "2-digit",
            second: "2-digit",
          });
          const tNow = turnRef.current;
          let finalReadSpeed = tNow.readSpeed || 0;
          let finalWriteSpeed = tNow.writeSpeed || 0;
          if (tNow.metricsStart && tNow.metricsLast) {
            if (!tNow.readFromLogMetrics) {
              const dpTok = tNow.metricsLast.pTok - tNow.metricsStart.pTok;
              const dpSec = tNow.metricsLast.pSec - tNow.metricsStart.pSec;
              if (dpTok > 0 && dpSec >= 0.05) {
                const rSpd = dpTok / dpSec;
                if (rSpd > 0 && rSpd < 50000) finalReadSpeed = rSpd;
              }
            }
            if (!tNow.writeFromLogMetrics) {
              const dgTok = tNow.metricsLast.gTok - tNow.metricsStart.gTok;
              const dgSec = tNow.metricsLast.gSec - tNow.metricsStart.gSec;
              if (dgTok > 0 && dgSec >= 0.05) {
                const wSpd = dgTok / dgSec;
                if (wSpd > 0 && wSpd < 2000) finalWriteSpeed = wSpd;
              }
            }
          }
          meta = {
            ...meta,
            durMs,
            writeMs,
            readMs,
            saat,
            measuredReadSpeed: finalReadSpeed,
            measuredWriteSpeed: finalWriteSpeed,
            status: ev.reason === "user_cancelled" ? "İptal" : "Tamamlandı",
          };
          Object.assign(turnMeta, meta);
          nextTokenMeta = ev.reason === "user_cancelled" ? "İptal edildi" : "Tamamlandı";
        } else if (t === "error") {
          blocks = appendBlock(
            blocks,
            "text",
            `\n\n**Hata:** ${ev.error || ev.message || ""}`
          );
        } else if (t === "token_usage") {
          const u = ev.usage || {};
          const lm = u.last_message || {};
          const ctxLen = u.context_length || u.input_tokens || 0;
          meta = {
            ...meta,
            inputTokens: u.input_tokens || 0,
            outputTokens: u.output_tokens || 0,
            contextLen: ctxLen,
            contextLimit: u.context_limit || 0,
            cachedInput: lm.cached_input_tokens || 0,
          };
          Object.assign(turnMeta, meta);
          if (ctxLen > 0) nextCtxLen = ctxLen;
          nextTokenMeta = `${(u.input_tokens || 0).toLocaleString()} giriş · ${(u.output_tokens || 0).toLocaleString()} çıkış token`;
        } else if (t === "context_compacted") {
          const before = Number(ev.before_tokens || 0);
          const after = Number(ev.after_tokens || 0);
          const note =
            ev.reason === "overflow_retry"
              ? `\n\n> **Bağlam taşması önlendi:** ${before.toLocaleString()} → ${after.toLocaleString()} token (otomatik yeniden deneniyor)\n\n`
              : `\n\n> **Bağlam otomatik sıkıştırıldı (Kademe ${ev.tier || 2}):** ${before.toLocaleString()} → ${after.toLocaleString()} token${ev.persisted ? " · kalıcı kaydedildi" : ""}\n\n`;
          blocks = appendBlock(blocks, "text", note);
          if (after > 0) nextCtxLen = after;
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

  return applyEventBatch;
}
