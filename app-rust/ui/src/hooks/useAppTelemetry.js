import { useEffect, useEffectEvent, useRef, useState } from "react";
import { api } from "../api.js";
import { mergeSessionContextsFromServer } from "../utils/contextMath.js";
import {
  createScrollLatch,
  onContainerScroll,
  onContentGrowth,
  onProgrammaticScrollToBottom,
  onUserUpwardIntent,
  onUserWheel,
} from "../utils/scrollLatch.js";

/** Sohbet en alttan izlenir; boş sohbetin karşılama ekranı ise baştan görünür. */
const followTop = (el) => (el.dataset.home ? 0 : el.scrollHeight);

export function useAppTelemetry({
  sbSearch, setStatus, setSessions, setModelsData,
  setSlots, setLiveMetrics, setSessionCtxById,
  setRunningSessionIds, setCompletedUnreadIds, toast,
  activeSessionRef, streamingRef, slotSampleRef, didMountSearchRef,
  scrollRef, chatContentRef, modelPopOpen, setModelPopOpen, modelPopRef,
  svcPopOpen, setSvcPopOpen, svcPopRef,
  slashOpen, setSlashOpen, slashPopRef, slashBtnRef,
  setStudioOpen, setCmdOpen,
  newChat, openSession, messages,
  setAtOpen,
  slashNavByKeyRef,
  inputRef, setPreviewArtifact, setRenamingId,
  slashIdx, streaming, turnRef,
}) {
  const sbSearchRef = useRef(sbSearch);
  sbSearchRef.current = sbSearch;
  const statusInFlightRef = useRef(false);
  const statusAbortRef = useRef(null);
  const failedStartRef = useRef(0);
  const slotsInFlightRef = useRef(false);
  const slotsAbortRef = useRef(null);

  const refreshStatus = async () => {
    if (statusInFlightRef.current) return;
    statusInFlightRef.current = true;
    statusAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    statusAbortRef.current = ctrl;
    try {
      const st = await api("/api/status", ctrl ? { signal: ctrl.signal } : {});
      setStatus(st);
      const failed = st?.services?.failed_start;
      if (failed && failedStartRef.current !== failed.started_at_ms) {
        failedStartRef.current = failed.started_at_ms;
        toast?.(`${failed.engine} motoru modeli yüklerken kapandı. Ayrıntı: ${failed.log}`, "err");
      }
    } catch {
      /* yoksay */
    } finally {
      if (statusAbortRef.current === ctrl) statusAbortRef.current = null;
      statusInFlightRef.current = false;
    }
  };

  const loadSessions = async (q) => {
    const query = q !== undefined ? q : sbSearchRef.current;
    try {
      const d = await api(`/api/sessions?limit=500&q=${encodeURIComponent(query ?? "")}`);
      const list = d.sessions || [];
      setSessions(list);
      setSessionCtxById((prev) =>
        mergeSessionContextsFromServer(prev, list, activeSessionRef.current, streamingRef.current)
      );
      return list;
    } catch {
      return null;
    }
  };

  const loadModels = async () => {
    try {
      const d = await api("/api/models");
      setModelsData(d);
    } catch {
      /* yoksay */
    }
  };

  // Bir kez kurulan dinleyici ve zamanlayıcılar her çalıştığında güncel işlevleri kullanır.
  const refreshStatusNow = useEffectEvent(refreshStatus);
  const loadSessionsNow = useEffectEvent(loadSessions);
  const loadModelsNow = useEffectEvent(loadModels);
  const openSessionNow = useEffectEvent(openSession);
  const newChatNow = useEffectEvent(newChat);
  const notify = useEffectEvent(toast);

  const wakeSlotsPollRef = useRef(null);
  const bgRunningRef = useRef(0);
  const activeStreamsCountRef = useRef(0);
  const prevActiveSidsRef = useRef([]);
  const lastRecallSeqRef = useRef(null);
  const reattachInFlightRef = useRef(false);

  // Tek merkezi /api/slots poller'ı (akışta 250ms, arka plan işi/sohbeti varken 500ms, boştayken 5sn)
  useEffect(() => {
    let alive = true;
    let timer = null;
    const schedule = () => {
      if (!alive) return;
      if (timer) clearTimeout(timer);
      const delay = streamingRef.current ? 250 : (bgRunningRef.current > 0 || activeStreamsCountRef.current > 0) ? 500 : 5000;
      timer = setTimeout(poll, delay);
    };
    const poll = async () => {
      if (!alive) return;
      if (document.hidden && !streamingRef.current) {
        schedule();
        return;
      }
      if (slotsInFlightRef.current) {
        schedule();
        return;
      }
      slotsInFlightRef.current = true;
      slotsAbortRef.current?.abort();
      const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
      slotsAbortRef.current = ctrl;
      try {
        const d = await api("/api/slots", ctrl ? { signal: ctrl.signal } : {});
        if (!alive) return;
        setSlots((prev) =>
          prev &&
          prev.is_processing === d.is_processing &&
          prev.phase === d.phase &&
          prev.n_ctx === d.n_ctx &&
          prev.n_past === d.n_past &&
          prev.n_prompt_tokens === d.n_prompt_tokens &&
          prev.n_prompt_tokens_cache === d.n_prompt_tokens_cache &&
          prev.n_prompt_tokens_processed === d.n_prompt_tokens_processed &&
          prev.n_decoded === d.n_decoded &&
          prev.context_fill?.source === d.context_fill?.source &&
          prev.context_fill?.state === d.context_fill?.state &&
          prev.context_fill?.used === d.context_fill?.used &&
          prev.context_fill?.max_context === d.context_fill?.max_context &&
          prev.context_fill?.pct === d.context_fill?.pct &&
          prev.context_fill?.cached === d.context_fill?.cached &&
          prev.context_fill?.reading === d.context_fill?.reading &&
          prev.context_fill?.answer === d.context_fill?.answer &&
          prev.strata_turn?.state === d.strata_turn?.state &&
          prev.strata_turn?.read_done_tokens === d.strata_turn?.read_done_tokens &&
          prev.strata_turn?.read_eta_s === d.strata_turn?.read_eta_s &&
          prev.strata_turn?.output_tokens === d.strata_turn?.output_tokens &&
          prev.strata_turn?.read_tps === d.strata_turn?.read_tps &&
          prev.strata_turn?.write_tps === d.strata_turn?.write_tps &&
          prev.strata_live?.prompt_done === d.strata_live?.prompt_done &&
          prev.strata_last?.hit_rate === d.strata_last?.hit_rate &&
          prev.bg_jobs_running === d.bg_jobs_running &&
          prev.bg_recall_seq === d.bg_recall_seq &&
          JSON.stringify(prev.bg_jobs || []) === JSON.stringify(d.bg_jobs || [])
            ? prev
            : d
        );

        if (d.strata_last?.id !== undefined && d.strata_last?.id !== null) {
          turnRef.current.lastStrataId = d.strata_last.id;
        }
        const sidNow = activeSessionRef?.current;
        bgRunningRef.current = Number(d.bg_jobs_running || 0);
        const recallSeq = Number(d.bg_recall_seq || 0);
        const prevRecallSeq = lastRecallSeqRef.current;
        lastRecallSeqRef.current = recallSeq;
        const activeSids = Array.isArray(d.active_stream_sessions) ? d.active_stream_sessions : [];
        activeStreamsCountRef.current = activeSids.length;
        const prevSids = prevActiveSidsRef.current;
        if (prevSids.join(",") !== activeSids.join(",")) {
          setRunningSessionIds?.(activeSids);
          const finishedOthers = prevSids.filter((id) => !activeSids.includes(id) && id !== sidNow);
          if (finishedOthers.length > 0) {
            setCompletedUnreadIds?.((prev) => {
              const merged = [...prev];
              for (const fid of finishedOthers) {
                if (!merged.includes(fid)) merged.push(fid);
              }
              return merged;
            });
            notify("Arka plandaki sohbet yanıtı hazır.");
            if (typeof window !== "undefined" && "Notification" in window && Notification.permission === "granted" && document.hidden) {
              try { new Notification("Minus", { body: "Arka plandaki sohbet yanıtı hazır." }); } catch {}
            }
          }
          // Durdurulan sohbet kapanırken okunan liste onu hâlâ çalışıyor gösterir; bitince yenilenir.
          if (prevSids.some((id) => !activeSids.includes(id))) loadSessionsNow();
          prevActiveSidsRef.current = activeSids;
        }
        if (
          !streamingRef.current &&
          !reattachInFlightRef.current &&
          sidNow &&
          (activeSids.includes(sidNow) || (prevRecallSeq !== null && recallSeq > prevRecallSeq))
        ) {
          reattachInFlightRef.current = true;
          Promise.resolve(openSessionNow(sidNow)).finally(() => {
            setTimeout(() => {
              reattachInFlightRef.current = false;
            }, 600);
          });
        }
        const strataExactUsed =
          d.context_fill?.source === "strata-metrics" ? Number(d.context_fill.used || 0) : null;
        if (strataExactUsed !== null && strataExactUsed > 0 && sidNow && streamingRef.current) {
          setSessionCtxById((prev) =>
            prev[sidNow] === strataExactUsed ? prev : { ...prev, [sidNow]: strataExactUsed }
          );
        } else {
          const liveCtxNow =
            Number(d.n_past || 0) > 0
              ? Number(d.n_past || 0)
              : Number(d.n_prompt_tokens || 0) + Number(d.n_decoded || 0);
          if (streamingRef.current && d.is_processing && sidNow && liveCtxNow > 0) {
            setSessionCtxById((prev) => {
              const cur = prev[sidNow] || 0;
              return liveCtxNow > cur ? { ...prev, [sidNow]: liveCtxNow } : prev;
            });
          }
        }
        if (!streamingRef.current) {
          return;
        }

        const t = turnRef.current;

        // Tek kaynak kuralı: Strata /metrics verisi geliyorsa istemci tarafında hiçbir tahmin/toplama/EMA yapma.
        if (d.strata_turn?.source === "strata-metrics") {
          const st = d.strata_turn;
          t.readTarget = Number(st.new_prompt_tokens || 0);
          t.readDone = Number(st.read_done_tokens || 0);
          t.cached = Number(st.cached_tokens || 0);
          t.readSpeed = Number(st.read_tps || 0);
          t.writeSpeed = Number(st.write_tps || 0);
          t.readFromLogMetrics = true;
          t.writeFromLogMetrics = true;
          t.wasProcessing = !!d.is_processing;
          setLiveMetrics({
            fromStrata: true,
            state: String(st.state || "idle"),
            promptTokens: Number(st.prompt_tokens || 0),
            outputTokens: Number(st.output_tokens || 0),
            cacheHitPct: Number(st.cache_hit_pct || 0),
            readTarget: t.readTarget,
            readDone: t.readDone,
            readRemaining: Number(st.read_remaining_tokens || 0),
            readPct: Number(st.read_pct || 0),
            readEtaSec: Number(st.read_eta_s || 0),
            cached: t.cached,
            readSpeed: t.readSpeed,
            writeSpeed: t.writeSpeed,
            decoded: Number(st.output_tokens || 0),
            reasonTokens: 0,
          });
          return;
        }

        const now = Date.now();
        const promptTotal = d.n_prompt_tokens || 0;
        const cached = d.n_prompt_tokens_cache || 0;
        const proc = d.n_prompt_tokens_processed || 0;
        const decodedNow = d.n_decoded || t.decoded || 0;

        if (d.is_processing) {
          if (!t.wasProcessing) {
            t.readTarget = 0;
            t.readDone = 0;
            t.readSpeed = 0;
            t.writeSpeed = 0;
            t.readFromLogMetrics = false;
            t.writeFromLogMetrics = false;
            slotSampleRef.current = null;
          }
          const needNow = Math.max(promptTotal - cached, 0);
          if (needNow > 0 && (t.readTarget === 0 || (proc === 0 && needNow > t.readTarget))) {
            t.readTarget = needNow;
          }
          t.cached = Math.max(t.cached, cached);
          t.readDone = Math.max(t.readDone, proc);
        }
        t.wasProcessing = !!d.is_processing;

        const prev = slotSampleRef.current;
        const lm = d.log_metrics;
        const m = d.metrics;
        let gotExactRead = false;
        let gotExactWrite = false;

        const isStrata = d.backend === "strata";
        if (lm) {
          const lr = Number(lm.read_tps || 0);
          const lw = Number(lm.write_tps || 0);
          if (lr >= 0 && lr < 50000) {
            t.readSpeed = lr;
            t.readFromLogMetrics = true;
            gotExactRead = true;
          }
          if (lw >= 0 && lw < 20000) {
            t.writeSpeed = lw;
            t.writeFromLogMetrics = true;
            gotExactWrite = true;
          }
        }
        if (isStrata) {
          t.readFromLogMetrics = true;
          t.writeFromLogMetrics = true;
          gotExactRead = true;
          gotExactWrite = true;
        }

        if (m && !isStrata && (!gotExactRead || !gotExactWrite)) {
          const curM = {
            pTok: m.prompt_tokens_total || 0,
            pSec: m.prompt_seconds_total || 0,
            gTok: m.tokens_predicted_total || 0,
            gSec: m.tokens_predicted_seconds_total || 0,
          };
          if (!t.metricsStart) {
            t.metricsStart = curM;
          }
          t.metricsLast = curM;

          const pm = t.metricsPrev;
          if (pm) {
            if (!gotExactRead) {
              const dpTok = curM.pTok - pm.pTok;
              const dpSec = curM.pSec - pm.pSec;
              if (dpTok > 0 && dpSec >= 0.05) {
                const instRead = dpTok / dpSec;
                if (instRead > 0 && instRead < 4000) {
                  t.readSpeed = t.readSpeed > 0 ? t.readSpeed * 0.55 + instRead * 0.45 : instRead;
                  gotExactRead = true;
                }
              }
            }
            if (!gotExactWrite) {
              const dgTok = curM.gTok - pm.gTok;
              const dgSec = curM.gSec - pm.gSec;
              if (dgTok > 0 && dgSec >= 0.05) {
                const instWrite = dgTok / dgSec;
                if (instWrite > 0 && instWrite < 500) {
                  t.writeSpeed = t.writeSpeed > 0 ? t.writeSpeed * 0.55 + instWrite * 0.45 : instWrite;
                  gotExactWrite = true;
                }
              }
            }
          }
          if (!pm || curM.pTok !== pm.pTok || curM.gTok !== pm.gTok) {
            t.metricsPrev = curM;
          }
        }

        // Fallback yalnızca Prometheus metriği ve log_metrics yokken çalışsın.
        if (prev && now - prev.ts >= 400) {
          const dt = (now - prev.ts) / 1000;
          const dRead = proc - prev.processed;
          const dWrite = decodedNow - prev.decoded;
          if (!m && !gotExactRead && prev.processed > 0 && dRead > 0) {
            const instRead = dRead / dt;
            if (instRead > 0 && instRead < 2500) {
              t.readSpeed = t.readSpeed > 0 ? t.readSpeed * 0.65 + instRead * 0.35 : instRead;
            }
          }
          if (!gotExactWrite && prev.decoded > 0 && dWrite > 0) {
            const instWrite = dWrite / dt;
            if (instWrite > 0 && instWrite < 500) {
              t.writeSpeed = t.writeSpeed > 0 ? t.writeSpeed * 0.65 + instWrite * 0.35 : instWrite;
            }
          }
        }
        slotSampleRef.current = { ts: now, processed: proc, decoded: decodedNow };

        setLiveMetrics({
          fromStrata: false,
          promptTokens: promptTotal,
          outputTokens: decodedNow,
          cacheHitPct: promptTotal > 0 ? Math.min(100, Math.round((t.cached / promptTotal) * 100)) : 0,
          readTarget: t.readTarget,
          readDone: t.readDone,
          cached: t.cached,
          readSpeed: t.readSpeed,
          writeSpeed: t.writeSpeed,
          decoded: t.decoded,
          reasonTokens: t.reasonTokens,
        });
      } catch {
        /* yoksay */
      } finally {
        if (slotsAbortRef.current === ctrl) slotsAbortRef.current = null;
        slotsInFlightRef.current = false;
        schedule();
      }
    };
    wakeSlotsPollRef.current = () => {
      if (timer) clearTimeout(timer);
      poll();
    };
    poll();
    return () => {
      alive = false;
      wakeSlotsPollRef.current = null;
      if (timer) clearTimeout(timer);
      slotsAbortRef.current?.abort();
      slotsAbortRef.current = null;
      slotsInFlightRef.current = false;
    };
  }, [
    activeSessionRef, streamingRef, turnRef, slotSampleRef, setSlots, setLiveMetrics, setSessionCtxById,
    setRunningSessionIds, setCompletedUnreadIds,
  ]);

  useEffect(() => {
    if (streaming) {
      wakeSlotsPollRef.current?.();
    }
  }, [streaming]);

  useEffect(() => {
    let mounted = true;
    let retryTimer = null;
    refreshStatusNow();
    loadModelsNow();
    const restoreLastSession = (attempt = 0) => {
      loadSessionsNow("").then((list) => {
        if (!mounted || activeSessionRef.current) return;
        if (!Array.isArray(list)) {
          if (attempt < 2) {
            retryTimer = setTimeout(() => restoreLastSession(attempt + 1), 600);
          }
          return;
        }
        try {
          const lastSid = localStorage.getItem("minus-last-session");
          if (lastSid && list.some((s) => s && s.id === lastSid)) {
            openSessionNow(lastSid);
          } else if (lastSid) {
            localStorage.removeItem("minus-last-session");
          }
        } catch {
          /* yoksay */
        }
      });
    };
    restoreLastSession(0);
    const iv = setInterval(() => {
      if (!document.hidden) refreshStatusNow();
    }, 1500);
    const onVis = () => {
      if (!document.hidden) refreshStatusNow();
    };
    document.addEventListener("visibilitychange", onVis);
    return () => {
      mounted = false;
      if (retryTimer) clearTimeout(retryTimer);
      clearInterval(iv);
      document.removeEventListener("visibilitychange", onVis);
      statusAbortRef.current?.abort();
      statusAbortRef.current = null;
      statusInFlightRef.current = false;
    };
  }, [activeSessionRef]);

  useEffect(() => {
    if (!didMountSearchRef.current) {
      didMountSearchRef.current = true;
      return;
    }
    const t = setTimeout(() => loadSessionsNow(sbSearch), 180);
    return () => clearTimeout(t);
  }, [sbSearch, didMountSearchRef]);

  const atBottomRef = useRef(true);
  const scrollLatchRef = useRef(null);
  if (!scrollLatchRef.current) {
    scrollLatchRef.current = createScrollLatch();
  }
  const [showScrollDown, setShowScrollDown] = useState(false);

  const syncAtBottom = (val) => {
    atBottomRef.current = val;
    if (scrollLatchRef.current) {
      scrollLatchRef.current.atBottom = val;
      if (val) scrollLatchRef.current.upwardLockUntil = 0;
    }
  };

  const scrollToBottom = (behavior = "smooth") => {
    const el = scrollRef.current;
    if (!el) return;
    syncAtBottom(true);
    setShowScrollDown(false);
    if (behavior === "smooth") {
      el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
      onProgrammaticScrollToBottom(scrollLatchRef.current, el.scrollHeight);
    } else {
      el.scrollTop = el.scrollHeight;
      onProgrammaticScrollToBottom(scrollLatchRef.current, el.scrollTop);
    }
  };

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const latch = scrollLatchRef.current;
    latch.lastScrollTop = el.scrollTop;

    const handleScroll = () => {
      // Dışarıdan atBottomRef.current = true yapıldıysa (yeni mesaj / sohbet açılışı) eşitle
      if (atBottomRef.current && !latch.atBottom && Date.now() >= latch.upwardLockUntil) {
        latch.atBottom = true;
      }
      const res = onContainerScroll(latch, {
        scrollTop: el.scrollTop,
        scrollHeight: el.scrollHeight,
        clientHeight: el.clientHeight,
      });
      atBottomRef.current = res.atBottom;
      setShowScrollDown(res.showScrollDown);
    };

    const handleWheel = (e) => {
      if (onUserWheel(latch, e.deltaY)) {
        atBottomRef.current = false;
        const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
        if (dist > 40) setShowScrollDown(true);
      }
    };

    let touchStartY = null;
    const handleTouchStart = (e) => {
      touchStartY = e.touches?.[0]?.clientY ?? null;
    };
    const handleTouchMove = (e) => {
      const y = e.touches?.[0]?.clientY;
      if (touchStartY !== null && y !== undefined && y > touchStartY + 4) {
        onUserUpwardIntent(latch);
        atBottomRef.current = false;
      }
    };

    el.addEventListener("scroll", handleScroll, { passive: true });
    el.addEventListener("wheel", handleWheel, { passive: true });
    el.addEventListener("touchstart", handleTouchStart, { passive: true });
    el.addEventListener("touchmove", handleTouchMove, { passive: true });

    const contentEl = chatContentRef.current;
    let ro = null;
    if (contentEl && typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(() => {
        if (atBottomRef.current && latch.atBottom) {
          el.scrollTop = followTop(el);
          latch.lastScrollTop = el.scrollTop;
          setShowScrollDown(false);
        } else {
          const { showScrollDown: nextShow } = onContentGrowth(latch, {
            scrollTop: el.scrollTop,
            scrollHeight: el.scrollHeight,
            clientHeight: el.clientHeight,
          });
          setShowScrollDown(nextShow);
        }
      });
      ro.observe(contentEl);
    }
    return () => {
      el.removeEventListener("scroll", handleScroll);
      el.removeEventListener("wheel", handleWheel);
      el.removeEventListener("touchstart", handleTouchStart);
      el.removeEventListener("touchmove", handleTouchMove);
      ro?.disconnect();
    };
  }, [scrollRef, chatContentRef]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const latch = scrollLatchRef.current;
    if (atBottomRef.current && Date.now() >= latch.upwardLockUntil) {
      latch.atBottom = true;
      el.scrollTop = followTop(el);
      latch.lastScrollTop = el.scrollTop;
      setShowScrollDown(false);
    } else {
      const { showScrollDown: nextShow } = onContentGrowth(latch, {
        scrollTop: el.scrollTop,
        scrollHeight: el.scrollHeight,
        clientHeight: el.clientHeight,
      });
      setShowScrollDown(nextShow);
    }
  }, [messages, streaming, scrollRef]);

  useEffect(() => {
    const onKey = (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setStudioOpen(true);
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
        e.preventDefault();
        setCmdOpen((v) => !v);
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "n") {
        e.preventDefault();
        newChatNow();
      }
      // Açık pencere Esc'i kendisi işler; aynı basış arkasındaki ekranı da kapatmasın.
      if (e.key === "Escape" && !e.defaultPrevented) {
        setModelPopOpen(false);
        setSvcPopOpen(false);
        setSlashOpen(false);
        setAtOpen(false);
        setPreviewArtifact(null);
        setStudioOpen(false);
        setCmdOpen(false);
        setRenamingId(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    setModelPopOpen, setSvcPopOpen, setSlashOpen, setAtOpen, setPreviewArtifact, setStudioOpen, setCmdOpen, setRenamingId,
  ]);

  useEffect(() => {
    if (!modelPopOpen && !svcPopOpen && !slashOpen) return;
    const onOutsideClick = (e) => {
      if (modelPopOpen && modelPopRef.current && !modelPopRef.current.contains(e.target)) {
        setModelPopOpen(false);
      }
      if (svcPopOpen && svcPopRef.current && !svcPopRef.current.contains(e.target)) {
        setSvcPopOpen(false);
      }
      if (
        slashOpen &&
        slashPopRef.current &&
        !slashPopRef.current.contains(e.target) &&
        (!slashBtnRef.current || !slashBtnRef.current.contains(e.target)) &&
        (!inputRef.current || !inputRef.current.contains(e.target))
      ) {
        setSlashOpen(false);
      }
    };
    document.addEventListener("mousedown", onOutsideClick);
    return () => document.removeEventListener("mousedown", onOutsideClick);
  }, [
    modelPopOpen, svcPopOpen, slashOpen, modelPopRef, svcPopRef, slashPopRef, slashBtnRef, inputRef,
    setModelPopOpen, setSvcPopOpen, setSlashOpen,
  ]);

  useEffect(() => {
    if (!slashOpen || !slashNavByKeyRef.current) return;
    slashNavByKeyRef.current = false;
    const container = slashPopRef.current;
    if (!container) return;
    if (slashIdx === 0) {
      container.scrollTop = 0;
      return;
    }
    const el = container.querySelector(`[data-slash-idx="${slashIdx}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [slashOpen, slashIdx, slashNavByKeyRef, slashPopRef]);

  return { refreshStatus, loadSessions, loadModels, scrollToBottom, atBottomRef, showScrollDown, setShowScrollDown };
}
