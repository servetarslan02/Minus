import { useRef } from "react";
import { api } from "../api.js";
import { appendBlock, appendStoredText, setCompactionBlock, settleToolBlocks, upsertToolBlock, extractPlainText, localDateStr } from "../utils/chatHelpers.js";

export function useSessionCrud({
  sessionId, setSessionId, sessions,
  messages, setMessages, setAttachUrl, setAttachedDocs,
  setTokenMeta, setStreaming, setEditingIdx, setEditDraft,
  setRenamingId, setRenameDraft, setSessionCtxById, setLatestCheckpoint, setQueuedItems, setAtOpen,
  abortRef, streamingRef, activeSessionRef, atBottomRef, inputRef, renameEscRef,
  resetTurnMetrics, loadSessions, sendMessageRef, toast, askConfirm, renameDraft,
}) {
  const sessionAbortRef = useRef(null);
  const openSeqRef = useRef(0);

  const newChat = () => {
    openSeqRef.current += 1;
    sessionAbortRef.current?.abort();
    sessionAbortRef.current = null;
    if (streamingRef.current) {
      abortRef.current?.abort();
      if (activeSessionRef.current) {
        api(`/api/sessions/${encodeURIComponent(activeSessionRef.current)}/stop`, {
          method: "POST",
        }).catch((e) => toast(`Önceki sohbetteki yanıt durdurulamadı: ${e.message}`, "err"));
      }
      abortRef.current = null;
      streamingRef.current = false;
      setStreaming(false);
    }
    resetTurnMetrics();
    activeSessionRef.current = null;
    setSessionId(null);
    try {
      localStorage.removeItem("minus-last-session");
    } catch {}
    setMessages([]);
    setEditingIdx(null);
    setEditDraft("");
    setAttachUrl("");
    setAttachedDocs([]);
    setQueuedItems([]);
    setLatestCheckpoint(null);
    setAtOpen(false);
    setTokenMeta("");
    atBottomRef.current = true;
    setTimeout(() => inputRef.current?.focus(), 40);
  };

  const openSession = async (id) => {
    const seq = ++openSeqRef.current;
    sessionAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    sessionAbortRef.current = ctrl;
    if (streamingRef.current && activeSessionRef.current !== id) {
      abortRef.current?.abort();
      abortRef.current = null;
      streamingRef.current = false;
      setStreaming(false);
    }
    resetTurnMetrics();
    // Açık sohbet yenileniyorsa (arka plan işi bitti, özetleme) ekran boşalmaz, kutuda hazırlanan yazı ve ekler durur.
    const refreshing = activeSessionRef.current === id && messages.length > 0;
    activeSessionRef.current = id;
    setSessionId(id);
    if (!refreshing) {
      setMessages([]);
      setLatestCheckpoint(null);
    }
    try {
      localStorage.setItem("minus-last-session", id);
    } catch {}
    if (!refreshing) {
      setEditingIdx(null);
      setEditDraft("");
      setAttachUrl("");
      setAttachedDocs([]);
      setAtOpen(false);
      setTokenMeta("");
    }
    api(`/api/queue/${encodeURIComponent(id)}`, ctrl ? { signal: ctrl.signal } : {})
      .then((q) => {
        if (openSeqRef.current === seq && activeSessionRef.current === id) {
          setQueuedItems(Array.isArray(q?.items) ? q.items : []);
        }
      })
      .catch(() => {
        if (openSeqRef.current === seq && activeSessionRef.current === id) setQueuedItems([]);
      });
    try {
      const d = await api(
        `/api/sessions/${encodeURIComponent(id)}?limit=2000`,
        ctrl ? { signal: ctrl.signal } : {}
      );
      if (openSeqRef.current !== seq || activeSessionRef.current !== id) return;
      const savedTurns = Array.isArray(d.turn_metrics) ? d.turn_metrics : [];
      const usedSavedIdx = new Set();
      const parsed = [];
      let lastCtx = Number(d.context_len || 0);
      if (lastCtx <= 0) {
        for (let ti = savedTurns.length - 1; ti >= 0; ti--) {
          const turnObj = savedTurns[ti];
          const turnCtx = Number(turnObj?.contextLen || turnObj?.inputTokens || 0);
          if (turnCtx > 0) {
            lastCtx = turnCtx;
            break;
          }
        }
      }
      let assistantIdx = 0;
      const boundaries = (Array.isArray(d.compactions) ? d.compactions : []).map((c) => Number(c.position));
      let pendingDivider = false;

      for (const item of d.messages || []) {
        const u = item.usage;
        const m = item.message;
        if (!m) continue;
        while (boundaries.length && item.position >= boundaries[0]) {
          boundaries.shift();
          pendingDivider = true;
        }
        const before = parsed[parsed.length - 1];
        if (pendingDivider && before?.role === "assistant") {
          before.blocks = setCompactionBlock(before.blocks, {});
          pendingDivider = false;
        }

        if (m.role === "user") {
          let t = m.content || "";
          if (!t && Array.isArray(m.multi_content)) {
            t = m.multi_content.map((p) => (p.type === "text" ? p.text : "[Görsel]")).join("\n");
          }
          // Yalnız görsel gönderilmişse metin boştur; mesaj yine görünür, önceki yanıt sonrakine yapışmaz.
          parsed.push({ role: "user", content: t || "[Görsel]", dbPosition: item.position });
        } else if (m.role === "assistant") {
          const prevMsg = parsed.length > 0 ? parsed[parsed.length - 1] : null;
          const mergeIntoPrev = prevMsg && prevMsg.role === "assistant";
          let blocks = mergeIntoPrev ? [...(prevMsg.blocks || [])] : [];
          if (pendingDivider) {
            blocks = setCompactionBlock(blocks, {});
            pendingDivider = false;
          }
          if (m.reasoning_content) {
            blocks = appendBlock(blocks, "reasoning", m.reasoning_content);
          }
          if (m.content) {
            blocks = appendStoredText(blocks, m.content);
          }
          for (const tc of m.tool_calls || []) {
            blocks = upsertToolBlock(blocks, {
              id: tc.id || "",
              name: tc.function?.name || tc.id || "tool",
              argsReplace:
                typeof tc.function?.arguments === "string"
                  ? tc.function.arguments
                  : JSON.stringify(tc.function?.arguments || {}, null, 2),
              done: false,
            });
          }
          const usageMeta = u
            ? {
                inputTokens: u.input_tokens || 0,
                outputTokens: u.output_tokens || 0,
                contextLen: u.context_length || 0,
                contextLimit: u.context_limit || 0,
                cachedInput: u.last_message?.cached_input_tokens || 0,
              }
            : {};
          // web_metrics.json'daki turn_index birleştirilmiş görünür asistan turunu sayar
          // (assistantTurnIndex = startingList.filter(m => m.role === "assistant").length).
          let savedMeta = {};
          if (!mergeIntoPrev) {
            const rawSaved = savedTurns[assistantIdx];
            if (rawSaved && typeof rawSaved === "object" && Object.keys(rawSaved).length > 0) {
              savedMeta = rawSaved;
              usedSavedIdx.add(assistantIdx);
            }
            assistantIdx += 1;
          }
          const nextMeta = {
            ...(mergeIntoPrev ? prevMsg.meta || {} : {}),
            ...savedMeta,
            ...Object.fromEntries(
              Object.entries(usageMeta).filter(([, v]) => Number(v) > 0)
            ),
          };
          if (mergeIntoPrev) {
            parsed[parsed.length - 1] = {
              ...prevMsg,
              dbPosition: item.position,
              blocks,
              meta: nextMeta,
            };
          } else {
            parsed.push({
              role: "assistant",
              dbPosition: item.position,
              blocks,
              meta: nextMeta,
            });
          }
        } else if (
          m.role === "tool" &&
          parsed.length > 0 &&
          parsed[parsed.length - 1].role === "assistant"
        ) {
          const last = parsed[parsed.length - 1];
          const tm = m.tool_meta && typeof m.tool_meta === "object" ? m.tool_meta : {};
          last.dbPosition = item.position;
          last.blocks = upsertToolBlock(last.blocks, {
            id: m.tool_call_id || "",
            name: m.name || "",
            result: String(m.content || "").slice(0, 4000),
            stdout: tm.stdout !== undefined ? String(tm.stdout).slice(0, 4000) : undefined,
            stderr: tm.stderr !== undefined ? String(tm.stderr).slice(0, 4000) : undefined,
            exitCode: tm.exit_code !== undefined ? tm.exit_code : undefined,
            isError: tm.is_error !== undefined ? !!tm.is_error : undefined,
            aborted: tm.stopped || undefined,
            durationMs: tm.duration_ms !== undefined ? tm.duration_ms : undefined,
            cached: tm.cached !== undefined ? !!tm.cached : undefined,
            offloadedPath: tm.offloaded_path || "",
            fileChanges: Array.isArray(tm.file_changes) ? tm.file_changes : undefined,
            done: true,
          });
        }
      }

      if (parsed.length > 0) {
        let lastAsstIdx = -1;
        for (let i = parsed.length - 1; i >= 0; i--) {
          if (parsed[i].role === "assistant") {
            lastAsstIdx = i;
            break;
          }
        }
        if (lastAsstIdx >= 0) {
          const lastMeta = parsed[lastAsstIdx].meta || {};
          if (!lastMeta.durMs && !lastMeta.measuredWriteSpeed) {
            for (let j = savedTurns.length - 1; j >= 0; j--) {
              if (
                !usedSavedIdx.has(j) &&
                savedTurns[j] &&
                typeof savedTurns[j] === "object" &&
                Object.keys(savedTurns[j]).length > 0
              ) {
                parsed[lastAsstIdx] = {
                  ...parsed[lastAsstIdx],
                  meta: { ...savedTurns[j], ...lastMeta },
                };
                break;
              }
            }
          }
        }
      }

      for (const msg of parsed) if (msg.role === "assistant") msg.blocks = settleToolBlocks(msg.blocks);
      setMessages(parsed);
      setLatestCheckpoint(d.latest_checkpoint || null);
      setSessionCtxById((prev) => ({
        ...prev,
        [id]: lastCtx > 0 || parsed.length === 0 ? lastCtx : (prev[id] || 0),
      }));
      if (!refreshing) atBottomRef.current = true;

      if (d.active_stream) {
        const uText = String(d.stream_user_text || "").trim();
        const wanted = uText || "[Görsel]";
        const at = parsed.findLastIndex((msg) => msg.role === "user" && msg.content.trim() === wanted);
        const base = at >= 0 ? parsed.slice(0, at + 1) : [...parsed, { role: "user", content: wanted }];
        sendMessageRef.current(undefined, base, {
          sid: id,
          startTs: Number(d.stream_start_ts || Date.now()),
          userText: uText,
        });
      }
    } catch (e) {
      if (e?.name === "AbortError") return;
      toast(e.message, "err");
    } finally {
      if (sessionAbortRef.current === ctrl) {
        sessionAbortRef.current = null;
      }
    }
  };

  const deleteSession = async (id, deleteFiles = false) => {
    try {
      const qs = deleteFiles ? "?delete_files=1" : "";
      const res = await api(`/api/sessions/${encodeURIComponent(id)}${qs}`, { method: "DELETE" });
      setSessionCtxById((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      if (activeSessionRef.current === id || sessionId === id) newChat();
      loadSessions();
      if (res?.delete_files_error) {
        toast(`Sohbet silindi ama klasör silinemedi: ${res.delete_files_error}`, "err");
      } else {
        toast(
          deleteFiles && res?.deleted_files
            ? "Sohbet ve çalışma klasöründeki dosyalar silindi."
            : "Sohbet silindi.",
          "ok"
        );
      }
    } catch (e) {
      toast(e.message || "Sohbet silinemedi.", "err");
    }
  };

  const requestDeleteSession = async (s) => {
    let sandbox = null;
    let unknown = false;
    try {
      sandbox = await api(`/api/sessions/${encodeURIComponent(s.id)}/sandbox`);
    } catch {
      unknown = true;
    }
    const fileCount = Number(sandbox?.file_count || 0);
    if (fileCount > 0) {
      const kb = Math.max(1, Math.round(Number(sandbox?.total_bytes || 0) / 1024));
      const choice = await askConfirm({
        title: "Sohbeti ve Dosyaları Sil",
        description: `"${s.title || "Yeni sohbet"}" sohbetine ait çalışma klasöründe ${fileCount} dosya (${kb} KB) bulunuyor. Dosyalar da silinsin mi?`,
        confirmText: "Sohbet + Dosyaları Sil",
        secondaryText: "Dosyalar Kalsın",
        cancelText: "Vazgeç",
        tone: "danger",
        icon: "trash",
      });
      if (choice === true) {
        deleteSession(s.id, true);
      } else if (choice === "secondary") {
        deleteSession(s.id, false);
      }
      return;
    }
    const ok = await askConfirm({
      title: "Sohbeti Sil",
      description: `"${s.title || "Yeni sohbet"}" sohbeti ve içindeki mesajlar kalıcı olarak silinecek.${unknown ? " Çalışma klasörüne bakılamadı; içinde dosya varsa diskte kalır." : ""}`,
      confirmText: "Sohbeti Sil",
      cancelText: "Vazgeç",
      tone: "danger",
      icon: "trash",
    });
    if (ok) deleteSession(s.id, false);
  };

  const toggleStarSession = async (s) => {
    try {
      await api(`/api/sessions/${encodeURIComponent(s.id)}/star`, {
        method: "POST",
        body: JSON.stringify({ starred: !s.starred }),
      });
      loadSessions();
    } catch (e) {
      if (e?.name === "AbortError") return;
      toast(e.message, "err");
    }
  };

  const startRenameSession = (s) => {
    if (renameEscRef) renameEscRef.current = false;
    setRenamingId(s.id);
    setRenameDraft(s.title || "");
  };

  const cancelRenameSession = () => {
    setRenamingId(null);
    setRenameDraft("");
  };

  const commitRenameSession = async (s) => {
    const trimmed = renameDraft.trim();
    setRenamingId(null);
    if (!trimmed || trimmed === (s.title || "")) return;
    try {
      await api(`/api/sessions/${encodeURIComponent(s.id)}/rename`, {
        method: "POST",
        body: JSON.stringify({ title: trimmed }),
      });
      loadSessions();
      toast("Sohbet yeniden adlandırıldı.");
    } catch (e) {
      if (e?.name === "AbortError") return;
      toast(e.message, "err");
    }
  };

  const exportChatMarkdown = () => {
    if (!messages.length) return;
    const activeSess = sessions.find((s) => s.id === sessionId);
    const title = activeSess?.title || "Minus Sohbet";
    const lines = [`# ${title}`, ""];
    for (const m of messages) {
      if (m.role === "user") {
        lines.push("## Kullanıcı", "", String(m.content || ""), "");
      } else {
        const body = extractPlainText(m);
        lines.push("## Minus", "", body || "(Boş yanıt)", "");
      }
    }
    const blob = new Blob([lines.join("\n")], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    const stamp = localDateStr();
    a.href = url;
    a.download = `minus-sohbet-${stamp}.md`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    toast("Sohbet dosyaya kaydedildi.");
  };

  return { newChat, openSession, deleteSession, requestDeleteSession, toggleStarSession, startRenameSession, cancelRenameSession, commitRenameSession, exportChatMarkdown };
}
