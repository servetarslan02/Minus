import React, { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";

/** Lazy modal/çekmece yükleme hatalarının tüm uygulamayı çökertmesini önleyen sınır. */
class UiErrorBoundary extends React.Component {
  constructor(props) {
    super(props);
    this.state = { hasError: false, message: "" };
  }
  static getDerivedStateFromError(err) {
    return { hasError: true, message: err?.message || String(err || "Bilinmeyen hata") };
  }
  render() {
    if (this.state.hasError) {
      return (
        <div className="fixed bottom-4 right-4 z-[90] max-w-sm rounded-xl border border-[var(--danger-border)] bg-[var(--bg-elevated)] p-3.5 text-xs text-[var(--text-primary)] shadow-xl">
          <div className="font-semibold text-[var(--danger-text)]">Panel yüklenemedi</div>
          <div className="mt-1 text-[var(--text-secondary)]">{this.state.message}</div>
          <button
            type="button"
            onClick={() => {
              this.props.onRecover?.();
              this.setState({ hasError: false, message: "" });
            }}
            className="mt-2.5 h-8 rounded-xl border border-[var(--border)] bg-[var(--bg-hover)] px-3 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-active)] transition cursor-pointer"
          >
            Kapat ve Yeniden Dene
          </button>
        </div>
      );
    }
    return this.props.children;
  }
}
import { buildSidebarTools, BUILTIN_SLASH_COMMANDS } from "./utils/appConstants.js";
import { AnimatePresence, motion } from "framer-motion";
import LiveErrorBanner from "./components/LiveErrorBanner.jsx";
import CompareModal from "./components/CompareModal.jsx";
import DiffDrawer from "./components/DiffDrawer.jsx";
import { api, fmtCtx } from "./api.js";
const StudioModal = lazy(() => import("./components/StudioModal.jsx"));
const CommandPalette = lazy(() => import("./components/CommandPalette.jsx"));
const ArtifactDrawer = lazy(() => import("./components/ArtifactDrawer.jsx"));
const AgentBrowserDrawer = lazy(() => import("./components/AgentBrowserDrawer.jsx"));
import { ConfirmDialog, ToastStack } from "./components/Notifications.jsx";
import StrataUpdateToast from "./components/StrataUpdateToast.jsx";


import { localDateStr } from "./utils/chatHelpers.js";
import ChatSidebar from "./components/chat/ChatSidebar.jsx";
import ChatTopBar from "./components/chat/ChatTopBar.jsx";
import ChatWelcome from "./components/chat/ChatWelcome.jsx";
import ChatMessageList from "./components/chat/ChatMessageList.jsx";
import ChatOutline from "./components/chat/ChatOutline.jsx";
import ChatComposer from "./components/chat/ChatComposer.jsx";
import TodoDock from "./components/chat/TodoDock.jsx";
import FileChangesDock, { extractSessionFileChanges } from "./components/chat/FileChangesDock.jsx";
import { resolveAcceptedMutationCount } from "./utils/floatingDockLayout.js";
import { useAppTelemetry } from "./hooks/useAppTelemetry.js";
import { useSessionActions } from "./hooks/useSessionActions.js";
import { useChatStream } from "./hooks/useChatStream.js";
import { useChatCommands } from "./hooks/useChatCommands.js";
import { useAttachments } from "./hooks/useAttachments.js";
import { useVoiceMic } from "./hooks/useVoiceMic.js";
export default function App() {
  const [theme, setTheme] = useState(() => {
    try {
      return localStorage.getItem("minus-theme") || "dark";
    } catch {
      return "dark";
    }
  });
  const [sbOpen, setSbOpen] = useState(true);
  const [status, setStatus] = useState(null);
  const [modelsData, setModelsData] = useState(null);
  const [sessions, setSessions] = useState([]);
  const [sbSearch, setSbSearch] = useState("");
  const [sbFilter, setSbFilter] = useState("all");
  const [sessionId, setSessionId] = useState(null);
  const [sessionCtxById, setSessionCtxById] = useState({});
  const [messages, setMessages] = useState([]);
  const [todos, setTodos] = useState([]);
  const [todoOpen, setTodoOpen] = useState(false);
  const [editingIdx, setEditingIdx] = useState(null);
  const [editDraft, setEditDraft] = useState("");
  const [input, setInput] = useState("");
  const [effort, setEffortState] = useState(() => {
    try {
      return localStorage.getItem("minus_effort") || "high";
    } catch {
      return "high";
    }
  });
  const effortSyncedFromModelsRef = useRef(false);
  useEffect(() => {
    try {
      localStorage.setItem("minus_effort", effort);
    } catch {}
  }, [effort]);
  const setEffort = useCallback((next, syncBackend = true) => {
    const raw = String(next || "high").trim().toLowerCase();
    const norm = raw === "none" ? "off" : raw;
    if (!["off", "low", "medium", "high", "xhigh"].includes(norm)) return;
    effortSyncedFromModelsRef.current = true;
    setEffortState(norm);
    if (!syncBackend) return;
    const activeId = modelsData?.active?.model || status?.active?.model || "";
    if (!activeId) return;
    api("/api/models/configure", {
      method: "POST",
      body: JSON.stringify({
        id: activeId,
        "reasoning-effort": norm,
        activate: false,
        restart_strata: false,
        load_vram: false,
        restart_agent: false,
      }),
    }).catch(() => {});
  }, [modelsData, status]);
  useEffect(() => {
    if (effortSyncedFromModelsRef.current || !modelsData?.models?.length) return;
    const activeId = modelsData?.active?.model || "";
    const m =
      modelsData.models.find((x) => x.active_strata) ||
      modelsData.models.find((x) => x.id === activeId || x.in_ini === activeId) ||
      modelsData.models.find((x) => x.has_strata_config) ||
      modelsData.models[0];
    if (!m) return;
    const raw = String(
      m.strata_config?.effort ||
      m.yaml_config?.provider_opts?.extra_body?.chat_template_kwargs?.reasoning_effort ||
      m.ini_config?.["reasoning-effort"] ||
      ""
    ).trim().toLowerCase();
    const norm = raw === "none" ? "off" : raw;
    if (["off", "low", "medium", "high", "xhigh"].includes(norm)) {
      effortSyncedFromModelsRef.current = true;
      setEffortState(norm);
    }
  }, [modelsData]);
  const [attachUrl, setAttachUrl] = useState("");
  const [attachedDocs, setAttachedDocs] = useState([]);
  const [webEnabled, setWebEnabled] = useState(() => {
    try {
      return localStorage.getItem("minus_web_enabled") !== "0";
    } catch {
      return true;
    }
  });
  const toggleWebEnabled = () => {
    setWebEnabled((prev) => {
      const next = !prev;
      try {
        localStorage.setItem("minus_web_enabled", next ? "1" : "0");
      } catch {}
      toast(
        next
          ? "Web arama ve tarayıcı araçları açıldı."
          : "Yerel mod: Web/tarayıcı araçları bu mesajlarda gizlendi."
      );
      return next;
    });
  };
  const [queuedItems, setQueuedItems] = useState([]);
  const [compacting, setCompacting] = useState(false);
  const [modelSwitching, setModelSwitching] = useState(false);
  const [strataUpdate, setStrataUpdate] = useState(null);
  const [strataUpdateVisible, setStrataUpdateVisible] = useState(false);
  const [strataUpdateBusy, setStrataUpdateBusy] = useState(false);
  const [strataUpdateProgress, setStrataUpdateProgress] = useState(null);

  const checkStrataUpdatesNow = async (silent = false) => {
    try {
      const res = await api("/api/strata/updates");
      setStrataUpdate(res);
      if (res?.ok && res?.has_update) {
        setStrataUpdateVisible(true);
        if (!silent) toast(res.summary || "Yeni Strata güncellemesi mevcut.");
      } else if (!silent) {
        if (res?.ok) toast("Strata bileşenleri güncel.");
        else toast(res?.error || "Strata güncelleme kontrolü başarısız.", "err");
      }
      return res;
    } catch (e) {
      if (!silent) toast(e?.message || "Güncelleme kontrol hatası.", "err");
      return null;
    }
  };

  const runStrataUpdateAction = async (action = "update") => {
    setStrataUpdateBusy(true);
    setStrataUpdateProgress(action === "update" ? { active: true, phase: "preparing", message: "Güncelleme başlatılıyor…", done_bytes: 0, total_bytes: 0, percent: 0, bytes_per_second: 0 } : null);
    let pollInFlight = false;
    let pollTimer = null;
    if (action === "update") {
      pollTimer = setInterval(async () => {
        if (pollInFlight) return;
        pollInFlight = true;
        try {
          const p = await api("/api/strata/update/progress");
          if (p) setStrataUpdateProgress(p);
        } catch {
        } finally {
          pollInFlight = false;
        }
      }, 400);
    }
    try {
      const res = await api("/api/strata/update", {
        method: "POST",
        body: JSON.stringify({ action }),
      });
      if (res?.ok) {
        toast(action === "rollback" ? "Önceki Strata motor sürümüne dönüldü." : "Strata güncellemesi tamamlandı.");
        setStrataUpdateVisible(false);
        await checkStrataUpdatesNow(true);
      } else {
        toast(res?.error || "Strata güncelleme işlemi başarısız.", "err");
      }
      return res;
    } catch (e) {
      toast(e?.message || "Güncelleme hatası.", "err");
      return null;
    } finally {
      if (pollTimer) clearInterval(pollTimer);
      setStrataUpdateBusy(false);
      setStrataUpdateProgress(null);
    }
  };

  useEffect(() => {
    const timer = setTimeout(() => { checkStrataUpdatesNow(true); }, 2500);
    const onManualCheck = () => { checkStrataUpdatesNow(false); };
    const onUpdateFound = (ev) => {
      if (ev?.detail) {
        setStrataUpdate(ev.detail);
        if (ev.detail.has_update) setStrataUpdateVisible(true);
      }
    };
    window.addEventListener("minus:check-strata-updates", onManualCheck);
    window.addEventListener("minus:strata-update-found", onUpdateFound);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("minus:check-strata-updates", onManualCheck);
      window.removeEventListener("minus:strata-update-found", onUpdateFound);
    };
  }, []);

  useEffect(() => {
    const onOpenBrowser = () => {
      setBrowserOpen(true);
      setBrowserRefreshTick((t) => t + 1);
    };
    const onAttachImage = (ev) => {
      const dataUrl = ev?.detail?.dataUrl;
      if (typeof dataUrl === "string" && dataUrl.startsWith("data:image/")) {
        setAttachUrl(dataUrl);
        toast(`3B açıdan fotoğraf sohbete eklendi${ev?.detail?.name ? `: ${ev.detail.name}` : "."}`);
        setTimeout(() => inputRef.current?.focus(), 40);
      }
    };
    window.addEventListener("minus:open-browser", onOpenBrowser);
    window.addEventListener("minus:attach-image", onAttachImage);
    return () => {
      window.removeEventListener("minus:open-browser", onOpenBrowser);
      window.removeEventListener("minus:attach-image", onAttachImage);
    };
  }, []);
  const [previewArtifact, setPreviewArtifact] = useState(null);
  const [diffFile, setDiffFile] = useState(null);
  const [diffMode, setDiffMode] = useState("diff");
  const [diffAllFiles, setDiffAllFiles] = useState([]);
  const [revertedPaths, setRevertedPaths] = useState(() => new Set());
  const [diffDismissedBySession, setDiffDismissedBySession] = useState(() => {
    try {
      const raw = localStorage.getItem("minus_diff_dismissed_v1");
      const parsed = raw ? JSON.parse(raw) : {};
      return parsed && typeof parsed === "object" ? parsed : {};
    } catch {
      return {};
    }
  });
  const [compareOpen, setCompareOpen] = useState(false);
  const [browserOpen, setBrowserOpen] = useState(false);

  const openDiffDrawer = (file, allFiles = [], mode = "diff") => {
    setBrowserOpen(false);
    setPreviewArtifact(null);
    setDiffMode(mode);
    setDiffFile(file);
    if (Array.isArray(allFiles) && allFiles.length > 0) setDiffAllFiles(allFiles);
  };
  const onAcceptOrDismissDiff = (acceptedCount, sig = "") => {
    const key = sessionId || "__none__";
    setDiffDismissedBySession((prev) => {
      const prevCnt = resolveAcceptedMutationCount(prev?.[key]);
      const nextCnt = Number.isFinite(acceptedCount) ? Math.max(prevCnt, Math.floor(acceptedCount)) : prevCnt;
      const next = { ...prev, [key]: { acceptedCount: nextCnt, sig } };
      try {
        localStorage.setItem("minus_diff_dismissed_v1", JSON.stringify(next));
      } catch {}
      return next;
    });
    setDiffFile(null);
  };
  const markPathsReverted = (paths) => {
    if (!Array.isArray(paths) || !paths.length) return;
    setRevertedPaths((prev) => {
      const next = new Set(prev);
      for (const p of paths) next.add(p);
      return next;
    });
  };
  useEffect(() => {
    setDiffFile(null);
    setDiffAllFiles([]);
    setRevertedPaths(new Set());
  }, [sessionId]);
  const [browserRefreshTick, setBrowserRefreshTick] = useState(0);
  const [rightPaneWidth, setRightPaneWidth] = useState(520);
  const [atOpen, setAtOpen] = useState(false);
  const [atQuery, setAtQuery] = useState("");
  const [atFiles, setAtFiles] = useState([]);
  const [atIdx, setAtIdx] = useState(0);
  const [listening, setListening] = useState(false);
  const mediaRecRef = useRef(null);
  const vadTimerRef = useRef(null);
  const vadAudioCtxRef = useRef(null);
  const inputTextRef = useRef(input);
  useEffect(() => {
    inputTextRef.current = input;
  }, [input]);
  const [cmdOpen, setCmdOpen] = useState(false);
  const [wsPopOpen, setWsPopOpen] = useState(false);
  const modelPopRef = useRef(null);
  const wsPopRef = useRef(null);
  const svcPopRef = useRef(null);
  const slashPopRef = useRef(null);
  const slashBtnRef = useRef(null);
  const [recentDirs, setRecentDirs] = useState(() => {
    try {
      return JSON.parse(localStorage.getItem("minus_recent_dirs") || "[]");
    } catch {
      return [];
    }
  });
  const [wsDraft, setWsDraft] = useState("");
  const [flavor, setFlavor] = useState("");
  const [workDir, setWorkDir] = useState("");
  const [latestCheckpoint, setLatestCheckpoint] = useState(null);
  const [autoSpeak, setAutoSpeak] = useState(() => {
    try {
      return localStorage.getItem("minus_auto_speak") === "1";
    } catch {
      return false;
    }
  });
  const autoSpeakRef = useRef(autoSpeak);
  useEffect(() => {
    autoSpeakRef.current = autoSpeak;
  }, [autoSpeak]);
  const toggleAutoSpeak = () => {
    setAutoSpeak((prev) => {
      const next = !prev;
      try {
        localStorage.setItem("minus_auto_speak", next ? "1" : "0");
      } catch {}
      if (!next && typeof window !== "undefined" && "speechSynthesis" in window) {
        window.speechSynthesis.cancel();
      }
      return next;
    });
  };
  const [streaming, setStreaming] = useState(false);
  const [runningSessionIds, setRunningSessionIds] = useState([]);
  const [completedUnreadIds, setCompletedUnreadIds] = useState([]);
  const [tokenMeta, setTokenMeta] = useState("");
  const [modelPopOpen, setModelPopOpen] = useState(false);
  const [svcPopOpen, setSvcPopOpen] = useState(false);
  const [backendCommands, setBackendCommands] = useState([]);
  const [slashOpen, setSlashOpen] = useState(false);
  const [slashIdx, setSlashIdx] = useState(0);
  const slashNavByKeyRef = useRef(false);
  const [renamingId, setRenamingId] = useState(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDialog, setConfirmDialog] = useState(null);
  const confirmResolverRef = useRef(null);
  const toastTimersRef = useRef(new Map());
  const [dragOver, setDragOver] = useState(false);
  const [studioOpen, setStudioOpen] = useState(false);
  const [studioTab, setStudioTab] = useState("models");
  const [toasts, setToasts] = useState([]);

  // Merkezi slot & canlı okuma/yazma metrikleri (tek polling döngüsü)
  const [slots, setSlots] = useState(null);
  const [liveMetrics, setLiveMetrics] = useState({
    readTarget: 0,
    readDone: 0,
    cached: 0,
    readSpeed: 0,
    writeSpeed: 0,
    decoded: 0,
    reasonTokens: 0,
  });

  const scrollRef = useRef(null);
  const chatContentRef = useRef(null);
  const fileRef = useRef(null);
  const inputRef = useRef(null);
  const abortRef = useRef(null);
  const streamingRef = useRef(false);
  const activeSessionRef = useRef(null);
  const slotSampleRef = useRef(null);
  const didMountSearchRef = useRef(false);
  const turnRef = useRef({ readTarget: 0, readDone: 0, cached: 0, readSpeed: 0, writeSpeed: 0, decoded: 0, reasonTokens: 0, wasProcessing: false, metricsStart: null, metricsPrev: null, metricsLast: null });

  streamingRef.current = streaming;
  activeSessionRef.current = sessionId;

  useEffect(() => {
    if (!sessionId) return;
    setCompletedUnreadIds((prev) => (prev.includes(sessionId) ? prev.filter((x) => x !== sessionId) : prev));
  }, [sessionId]);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    try {
      localStorage.setItem("minus-theme", theme);
    } catch {}
  }, [theme]);

  useEffect(() => {
    const timers = toastTimersRef.current;
    return () => {
      timers.forEach((t) => clearTimeout(t));
      timers.clear();
    };
  }, []);

  const dismissToast = (id) => {
    const timer = toastTimersRef.current.get(id);
    if (timer) {
      clearTimeout(timer);
      toastTimersRef.current.delete(id);
    }
    setToasts((prev) => prev.filter((t) => t.id !== id));
  };

  const toast = (msg, kind = "ok") => {
    const text = String(msg || "").trim();
    if (!text) return;
    setToasts((prev) => {
      const existing = prev.find((t) => t.msg === text && t.kind === kind);
      if (existing) {
        const oldTimer = toastTimersRef.current.get(existing.id);
        if (oldTimer) clearTimeout(oldTimer);
        const timer = setTimeout(() => {
          toastTimersRef.current.delete(existing.id);
          setToasts((cur) => cur.filter((t) => t.id !== existing.id));
        }, 3600);
        toastTimersRef.current.set(existing.id, timer);
        return prev;
      }
      const id = Date.now() + Math.random();
      const timer = setTimeout(() => {
        toastTimersRef.current.delete(id);
        setToasts((cur) => cur.filter((t) => t.id !== id));
      }, 3600);
      toastTimersRef.current.set(id, timer);
      return [...prev.slice(-2), { id, msg: text, kind }];
    });
  };

  const askConfirm = (opts) =>
    new Promise((resolve) => {
      if (confirmResolverRef.current) {
        confirmResolverRef.current(false);
      }
      confirmResolverRef.current = resolve;
      setConfirmDialog(opts);
    });

  const resolveConfirm = (val) => {
    const fn = confirmResolverRef.current;
    confirmResolverRef.current = null;
    setConfirmDialog(null);
    if (fn) fn(typeof val === "string" ? val : Boolean(val));
  };

  const resetTurnMetrics = () => {
    slotSampleRef.current = null;
    turnRef.current = {
      readTarget: 0,
      readDone: 0,
      cached: 0,
      readSpeed: 0,
      writeSpeed: 0,
      decoded: 0,
      reasonTokens: 0,
      wasProcessing: false,
      metricsStart: null,
      metricsPrev: null,
      metricsLast: null,
    };
    setLiveMetrics({
      readTarget: 0,
      readDone: 0,
      cached: 0,
      readSpeed: 0,
      writeSpeed: 0,
      decoded: 0,
      reasonTokens: 0,
    });
  };

  const sendMessageRef = useRef(null);
  const enqueuePromptRef = useRef(null);
  const compactingRef = useRef(false);
  const modelLoadingRef = useRef(false);
  const pendingBusyDrainRef = useRef(false);
  const busyDrainInFlightRef = useRef(false);
  const newChatRef = useRef(null);
  const openSessionRef = useRef(null);
  compactingRef.current = compacting;

  const openStudio = (tab = "models") => {
    setStudioTab(tab);
    setStudioOpen(true);
  };

  const {
    refreshStatus, loadSessions, loadModels, scrollToBottom,
    atBottomRef, showScrollDown, setShowScrollDown,
  } = useAppTelemetry({
    sbSearch, setStatus, setSessions, setModelsData,
    setSlots, setLiveMetrics, setSessionCtxById, setQueuedItems, setLatestCheckpoint,
    setRunningSessionIds, setCompletedUnreadIds, toast,
    activeSessionRef, streamingRef, slotSampleRef, didMountSearchRef,
    scrollRef, chatContentRef, modelPopOpen, setModelPopOpen, modelPopRef,
    svcPopOpen, setSvcPopOpen, svcPopRef, wsPopOpen, setWsPopOpen, wsPopRef,
    slashOpen, setSlashOpen, slashPopRef, slashBtnRef,
    setStudioOpen, setStudioTab, setCmdOpen,
    newChat: () => newChatRef.current?.(),
    openSession: (id) => openSessionRef.current?.(id),
    messages, sessionId,
    setBackendCommands, setAtOpen, setAtQuery, setAtIdx, input, setSlashIdx,
    slashNavByKeyRef,
    inputRef, mediaRecRef, sessions, setPreviewArtifact, setRenamingId, setWorkDir,
    slashIdx, streaming, turnRef, vadAudioCtxRef, vadTimerRef, workDir,
  });

  const {
    newChat, openSession, deleteSession, requestDeleteSession, toggleStarSession,
    startRenameSession, cancelRenameSession, commitRenameSession, exportChatMarkdown,
    truncateFromIndex, startEditMessage, cancelEditMessage, rewindMessage,
    saveEditAndResend, regenerateFromAssistant, quickSvc, activateModel,
  } = useSessionActions({
    sessionId, setSessionId, sessions, setSessions,
    messages, setMessages, setInput, setAttachUrl, setAttachedDocs,
    setTokenMeta, streaming, setStreaming, setEditingIdx, setEditDraft,
    setRenamingId, setRenameDraft, setModelPopOpen, setSvcPopOpen, setModelSwitching,
    setSessionCtxById, setLatestCheckpoint, setQueuedItems, setAtOpen,
    abortRef, streamingRef, activeSessionRef, atBottomRef, inputRef,
    resetTurnMetrics, loadSessions, loadModels, refreshStatus,
    sendMessageRef, toast, askConfirm, editDraft, renameDraft,
  });
  newChatRef.current = newChat;
  openSessionRef.current = openSession;

  const { runCompactSession, runBuiltinSlashCommand } = useChatCommands({
    sessionId, activeSessionRef, compacting, setCompacting, setInput, setSlashOpen,
    setBrowserOpen, setTheme, setSessionCtxById,
    newChat, openSession, openStudio, loadSessions, exportChatMarkdown,
    refreshStatus, toast,
    activeModel: status?.active?.model || "",
    effort, input, messages, sessions, setEffort, streaming,
  });

  const { sendMessage, stopStream, steerMessage } = useChatStream({
    status, flavor,
    input, setInput, attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
    streaming, setStreaming, sessionId, setSessionId, setSessions,
    messages, setMessages, setTokenMeta, setSessionCtxById, setQueuedItems,
    setBrowserOpen, setBrowserRefreshTick, setSlashOpen, setAtOpen,
    setTodos, setTodoOpen,
    webEnabled, effort, workDir,
    abortRef, streamingRef, activeSessionRef, atBottomRef, autoSpeakRef, turnRef, inputRef, sendMessageRef,
    compactingRef, modelLoadingRef, enqueuePromptRef,
    resetTurnMetrics, loadSessions, toast, runBuiltinSlashCommand,
  });
  sendMessageRef.current = sendMessage;

  // Her sohbetin kendi ayrı ajan planı vardır; sohbet değiştiğinde yalnızca o sohbetin aktif planı yüklenir.
  useEffect(() => {
    setTodos([]);
    setTodoOpen(false);
    if (!sessionId) return;
    let cancelled = false;
    api(`/api/todos?session_id=${encodeURIComponent(sessionId)}`)
      .then((d) => {
        if (cancelled) return;
        const list = Array.isArray(d?.todos) ? d.todos : [];
        const hasPending = list.some((it) => String(it.durum || "").toLowerCase() !== "bitti");
        if (hasPending) {
          setTodos(list);
          setTodoOpen(true);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  const addTodoItem = async (aciklama) => {
    try {
      const res = await api("/api/todos", {
        method: "POST",
        body: JSON.stringify({ aciklama, session_id: sessionId || undefined }),
      });
      if (res?.item) {
        setTodos((prev) => [...prev, res.item]);
        setTodoOpen(true);
      }
    } catch (e) {
      toast(`Görev eklenemedi: ${e.message}`, "err");
    }
  };

  const updateTodoItem = async (id, durum) => {
    setTodos((prev) => prev.map((it) => (it.id === id ? { ...it, durum } : it)));
    try {
      await api("/api/todos/update", {
        method: "POST",
        body: JSON.stringify({ id, durum, session_id: sessionId || undefined }),
      });
    } catch (e) {
      toast(`Görev güncellenemedi: ${e.message}`, "err");
    }
  };

  const deleteTodoItem = async (id) => {
    setTodos((prev) => prev.filter((it) => it.id !== id));
    try {
      await api("/api/todos/delete", {
        method: "POST",
        body: JSON.stringify({ id, session_id: sessionId || undefined }),
      });
    } catch (e) {
      toast(`Görev silinemedi: ${e.message}`, "err");
    }
  };

  const clearCompletedTodos = async () => {
    setTodos((prev) => prev.filter((it) => String(it.durum || "").toLowerCase() !== "bitti"));
    try {
      await api("/api/todos/clear", {
        method: "POST",
        body: JSON.stringify({ only_completed: true, session_id: sessionId || undefined }),
      });
    } catch (e) {
      toast(`Görevler temizlenemedi: ${e.message}`, "err");
    }
  };

  const clearAllTodos = async () => {
    setTodos([]);
    setTodoOpen(false);
    try {
      await api("/api/todos/clear", {
        method: "POST",
        body: JSON.stringify({ only_completed: false, session_id: sessionId || undefined }),
      });
      toast("Ajan planı temizlendi.");
    } catch (e) {
      toast(`Plan temizlenemedi: ${e.message}`, "err");
    }
  };

  const {
    attachImageFile, attachAnyFile, pickWorkspaceFile,
    enqueuePrompt, cancelQueuedPrompt, selectWorkspaceDir,
  } = useAttachments({
    workDir, setWorkDir, setWsDraft, setWsPopOpen, setRecentDirs,
    sessionId, activeSessionRef, setSessionId, setSessionCtxById, loadSessions, setQueuedItems,
    setAttachUrl, attachedDocs, setAttachedDocs,
    atOpen, atQuery, setAtFiles, setAtOpen, setAtIdx, setAtQuery,
    input, setInput, inputRef, compactingRef, modelLoadingRef,
    onEnqueuedDuringBusy: () => {
      pendingBusyDrainRef.current = true;
    },
    toast,
  });
  enqueuePromptRef.current = enqueuePrompt;

  const { blobToWavBase64, cleanupVad, toggleMic } = useVoiceMic({
    listening, setListening, setInput,
    mediaRecRef, vadAudioCtxRef, vadTimerRef,
    streamingRef, inputTextRef, inputRef, sendMessageRef,
    sendMessage, enqueuePrompt, toast,
  });
  const today = localDateStr();
  const weekAgo = localDateStr(new Date(Date.now() - 7 * 864e5));
  const sessionActivityMs = (s) => {
    const u = Number(s?.updated_at_ms || 0);
    if (u > 0) return u;
    const c = Date.parse(String(s?.created_at || ""));
    return Number.isNaN(c) ? 0 : c;
  };
  const { starredCount, visibleSessions, groups } = useMemo(() => {
    const starred = sessions.filter((s) => s.starred).length;
    const vis = (sbFilter === "starred" ? sessions.filter((s) => s.starred) : sessions)
      .slice()
      .sort((a, b) => {
        const starDiff = (b.starred ? 1 : 0) - (a.starred ? 1 : 0);
        if (starDiff !== 0) return starDiff;
        const tsDiff = sessionActivityMs(b) - sessionActivityMs(a);
        if (tsDiff !== 0) return tsDiff;
        return String(b.created_at || "").localeCompare(String(a.created_at || ""));
      });
    const grp = { Yıldızlı: [], Bugün: [], "Son 7 gün": [], "Daha eski": [] };
    for (const s of vis) {
      if (s.starred) {
        grp["Yıldızlı"].push(s);
        continue;
      }
      const actMs = sessionActivityMs(s);
      const d = actMs > 0 ? localDateStr(new Date(actMs)) : String(s.created_at || "").slice(0, 10);
      if (d >= today) grp["Bugün"].push(s);
      else if (d >= weekAgo) grp["Son 7 gün"].push(s);
      else grp["Daha eski"].push(s);
    }
    return { starredCount: starred, visibleSessions: vis, groups: grp };
  }, [sessions, sbFilter, today, weekAgo]);

  const activeSession = sessions.find((s) => s.id === sessionId) || null;
  const activeModel = status?.active?.model || "Model yükleniyor…";
  const activeCtx = status?.active?.cloud_provider
    ? (Number(status?.active?.context_size || 0) || 128000)
    : (Number(slots?.n_ctx || 0) || status?.active?.context_size || 262144);
  const currentSessionCtx = sessionId ? sessionCtxById[sessionId] || 0 : 0;
  const rightDrawerOpen = Boolean(browserOpen || diffFile || previewArtifact);
  const acceptedCount = resolveAcceptedMutationCount(diffDismissedBySession?.[sessionId || "__none__"]);
  const fileSummary = useMemo(
    () => extractSessionFileChanges(messages, acceptedCount),
    [messages, acceptedCount]
  );
  const agentUp = Boolean(status?.services?.agent_api?.running);
  const llamaUp = Boolean(status?.services?.llama_server?.running);
  const strataUp = Boolean(status?.services?.strata?.running);
  const modelUp = llamaUp || strataUp;
  const cloudActive = Boolean(status?.active?.cloud_provider);
  const strataStarting = Boolean(status?.services?.strata?.starting);
  const strataNotReady = Boolean(status?.services?.strata?.running && status?.services?.strata?.ready === false);
  const modelLoading = Boolean(
    modelSwitching ||
    (!cloudActive && (
      status?.services?.model_loading ||
      strataStarting ||
      strataNotReady ||
      (!status && !modelUp)
    ))
  );
  modelLoadingRef.current = modelLoading;

  useEffect(() => {
    if (compacting || modelLoading) {
      if (queuedItems.length > 0) {
        pendingBusyDrainRef.current = true;
      }
      return;
    }
    if (
      !pendingBusyDrainRef.current ||
      busyDrainInFlightRef.current ||
      streaming ||
      streamingRef.current ||
      !sessionId ||
      queuedItems.length === 0
    ) {
      return;
    }
    const targetSid = sessionId;
    pendingBusyDrainRef.current = false;
    busyDrainInFlightRef.current = true;
    api(`/api/queue/${encodeURIComponent(targetSid)}/pop`, { method: "POST" })
      .then((qRes) => {
        if (activeSessionRef.current !== targetSid) return;
        const nextContent = qRes?.item?.content;
        if (nextContent) {
          setQueuedItems((prev) => prev.filter((it) => it.id !== qRes.item.id));
          toast("Kuyruktaki mesaj otomatik gönderiliyor…");
          setTimeout(() => {
            if (
              activeSessionRef.current === targetSid &&
              !compactingRef.current &&
              !modelLoadingRef.current &&
              !streamingRef.current
            ) {
              sendMessageRef.current?.(nextContent);
            } else {
              // Pop edilmiş mesajı düşürme: durum yeniden meşgulse aynı oturumun kuyruğuna geri ekle.
              api(`/api/queue/${encodeURIComponent(targetSid)}`, {
                method: "POST",
                body: JSON.stringify({ content: nextContent }),
              })
                .then((re) => {
                  pendingBusyDrainRef.current = true;
                  if (activeSessionRef.current === targetSid && re?.item) {
                    setQueuedItems((prev) => [re.item, ...prev]);
                  }
                })
                .catch(() => {});
            }
          }, 120);
        } else {
          setQueuedItems([]);
        }
      })
      .catch(() => {})
      .finally(() => {
        busyDrainInFlightRef.current = false;
      });
  }, [compacting, modelLoading, streaming, sessionId, queuedItems.length]);
  const activeEngineLabel = status?.active?.cloud_provider
    ? (status.active.cloud_name || status.active.cloud_provider)
    : (strataUp ? "Strata" : llamaUp ? "GGUF" : "");
  const activeMissing = (modelsData?.models || []).some(
    (m) => m.in_ini === activeModel && m.missing_on_disk
  );
  const seenCmdKeys = new Set(BUILTIN_SLASH_COMMANDS.map((c) => c.key));
  const commandsList = [
    ...BUILTIN_SLASH_COMMANDS,
    ...backendCommands.filter((c) => !seenCmdKeys.has(c.key)),
  ];
  const slashQuery = input.startsWith("/") ? input.slice(1).split(/\s+/)[0].toLowerCase() : "";
  const filteredCommands = commandsList.filter(
    (c) =>
      !slashQuery ||
      String(c.key || "").toLowerCase().includes(slashQuery) ||
      String(c.desc || "").toLowerCase().includes(slashQuery)
  );
  const hourNow = new Date().getHours();
  const greeting =
    hourNow < 6
      ? "İyi geceler"
      : hourNow < 12
        ? "Günaydın"
        : hourNow < 18
          ? "İyi günler"
          : "İyi akşamlar";

  const SIDEBAR_TOOLS = buildSidebarTools(modelUp);

  const forkFromMessage = async (msgIdx) => {
    const sid = activeSessionRef?.current || sessionId;
    if (!sid || streaming) return;
    const targetMsg = Array.isArray(messages) ? messages[msgIdx] : null;
    const upToPos = Number.isInteger(targetMsg?.dbPosition) ? targetMsg.dbPosition : null;
    const payload = { up_to_index: msgIdx };
    if (upToPos !== null) payload.up_to_position = upToPos;
    try {
      const res = await api(`/api/sessions/${encodeURIComponent(sid)}/fork`, {
        method: "POST",
        body: JSON.stringify(payload),
      });
      if (res?.ok && res.id) {
        await loadSessions();
        await openSession(res.id);
        toast(`Yeni sohbet dalı açıldı: ${res.title || "[Dal]"}`);
      } else {
        toast(res?.error || "Dallandırma başarısız.", "err");
      }
    } catch (e) {
      toast(`Dallandırma hatası: ${e.message}`, "err");
    }
  };

  const ctx = { abortRef, activateModel, activeCtx, activeEngineLabel, activeMissing, activeModel, activeSession, activeSessionRef, addTodoItem, agentUp, askConfirm, atBottomRef, atFiles, atIdx, atOpen, atQuery, attachAnyFile, attachedDocs, attachImageFile, attachUrl, autoSpeak, autoSpeakRef, backendCommands, blobToWavBase64, browserOpen, browserRefreshTick, BUILTIN_SLASH_COMMANDS, cancelEditMessage, cancelQueuedPrompt, cancelRenameSession, chatContentRef, cleanupVad, clearCompletedTodos, cmdOpen, commandsList, commitRenameSession, compacting, compareOpen, completedUnreadIds, confirmDialog, confirmResolverRef, currentSessionCtx, deleteSession, deleteTodoItem, didMountSearchRef, diffAllFiles, diffDismissedBySession, diffFile, diffMode, dismissToast, dragOver, editDraft, editingIdx, effort, enqueuePrompt, exportChatMarkdown, fileRef, filteredCommands, flavor, forkFromMessage, greeting, groups, hourNow, input, inputRef, inputTextRef, latestCheckpoint, listening, liveMetrics, llamaUp, loadModels, loadSessions, markPathsReverted, mediaRecRef, messages, modelLoading, modelPopOpen, modelPopRef, modelsData, modelUp, newChat, onAcceptOrDismissDiff, openDiffDrawer, openSession, openStudio, pickWorkspaceFile, previewArtifact, queuedItems, quickSvc, recentDirs, refreshStatus, regenerateFromAssistant, renameDraft, renamingId, requestDeleteSession, resetTurnMetrics, resolveConfirm, revertedPaths, rewindMessage, rightPaneWidth, runBuiltinSlashCommand, runCompactSession, runningSessionIds, saveEditAndResend, sbFilter, sbOpen, sbSearch, scrollRef, scrollToBottom, seenCmdKeys, selectWorkspaceDir, sendMessage, sessionCtxById, sessionId, sessions, setAtFiles, setAtIdx, setAtOpen, setAtQuery, setAttachedDocs, setAttachUrl, setAutoSpeak, setBrowserOpen, setBrowserRefreshTick, setCmdOpen, setCompacting, setCompareOpen, setCompletedUnreadIds, setConfirmDialog, setDiffAllFiles, setDiffFile, setDragOver, setEditDraft, setEditingIdx, setEffort, setFlavor, setInput, setLatestCheckpoint, setListening, setLiveMetrics, setMessages, setModelPopOpen, setModelsData, setPreviewArtifact, setQueuedItems, setRecentDirs, setRenameDraft, setRenamingId, setRevertedPaths, setRightPaneWidth, setRunningSessionIds, setSbFilter, setSbOpen, setSbSearch, setSessionCtxById, setSessionId, setSessions, setShowScrollDown, setSlashIdx, setSlashOpen, setSlots, setStatus, setStreaming, setStudioOpen, setStudioTab, setSvcPopOpen, setTheme, setToasts, setTodoOpen, setTodos, setTokenMeta, setWebEnabled, setWorkDir, setWsDraft, setWsPopOpen, showScrollDown, SIDEBAR_TOOLS, slashBtnRef, slashIdx, slashNavByKeyRef, slashOpen, slashPopRef, slashQuery, slots, slotSampleRef, starredCount, startEditMessage, startRenameSession, status, steerMessage, stopStream, strataUp, streaming, streamingRef, studioOpen, studioTab, svcPopOpen, svcPopRef, theme, toast, toasts, toastTimersRef, today, todoOpen, todos, toggleAutoSpeak, toggleMic, toggleStarSession, toggleWebEnabled, tokenMeta, truncateFromIndex, turnRef, updateTodoItem, vadAudioCtxRef, vadTimerRef, visibleSessions, webEnabled, weekAgo, workDir, wsDraft, wsPopOpen, wsPopRef };
  return (
    <div className="flex h-screen w-screen app-glass-bg text-[var(--text-primary)] overflow-hidden">
      <AnimatePresence>
        {(modelPopOpen || svcPopOpen) && (
          <motion.div
            key="popover-backdrop"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.14 }}
            className="fixed inset-0 z-10"
            onClick={() => {
              setModelPopOpen(false);
              setSvcPopOpen(false);
            }}
          />
        )}
      </AnimatePresence>

      {/* ================= SIDEBAR ================= */}
      <ChatSidebar ctx={ctx} />

      {/* ================= MAIN STAGE ================= */}
      <main
        onDragOver={(e) => {
          if (Array.from(e.dataTransfer?.types || []).includes("Files")) {
            e.preventDefault();
            setDragOver(true);
          }
        }}
        onDragLeave={(e) => {
          if (e.currentTarget === e.target) setDragOver(false);
        }}
        onDrop={(e) => {
          e.preventDefault();
          setDragOver(false);
          const files = Array.from(e.dataTransfer?.files || []);
          for (const f of files) attachAnyFile(f);
        }}
        className="flex-1 flex flex-col min-w-0 h-screen relative"
      >
        <ChatTopBar ctx={ctx} />
        <LiveErrorBanner
          onSendErrorToAgent={(report) => {
            setInput(report);
            toast("Canlı hata raporu mesaj kutusuna eklendi — Enter ile gönderebilirsin.");
            setTimeout(() => inputRef.current?.focus(), 40);
          }}
        />
        {(() => {
          const fileDockVisible = !rightDrawerOpen && fileSummary.files.length > 0;
          const todoDockVisible = !rightDrawerOpen && Array.isArray(todos) && todos.length > 0;
          const hasRightDock = fileDockVisible || todoDockVisible;
          const contentPadCls = hasRightDock
            ? "lg:pr-[252px] xl:pl-[184px] 2xl:px-[252px]"
            : !rightDrawerOpen && messages.length > 0
            ? "xl:px-[184px] 2xl:px-[252px]"
            : "";
          return (
            <>
              <ChatOutline messages={messages} scrollRef={scrollRef} hidden={rightDrawerOpen} />
              <div className="pointer-events-none absolute inset-0 z-30 pt-[64px] pr-3 pb-24 flex flex-col items-end gap-3">
                <FileChangesDock
                  sessionId={sessionId}
                  messages={messages}
                  streaming={streaming}
                  hidden={rightDrawerOpen}
                  diffFile={diffFile}
                  onOpenDiff={openDiffDrawer}
                  revertedPaths={revertedPaths}
                  onMarkReverted={markPathsReverted}
                  acceptedCount={acceptedCount}
                  onAcceptOrDismiss={onAcceptOrDismissDiff}
                  toast={toast}
                />
                <TodoDock
                  todos={todos}
                  streaming={streaming}
                  hidden={rightDrawerOpen}
                  hasTopDock={fileDockVisible}
                  onClearAll={clearAllTodos}
                />
              </div>
              {/* ================= CHAT STREAM ================= */}
              <div
                ref={scrollRef}
                style={messages.length === 0 ? { backgroundImage: "var(--canvas-glow)" } : undefined}
                className={`flex-1 overflow-y-auto px-4 sm:px-6 pt-6 pb-12 transition-[padding] duration-200 ${contentPadCls}`}
              >
                <div ref={chatContentRef} className="max-w-[760px] mx-auto flex flex-col gap-6 min-h-full">
                  {messages.length === 0 ? (
                    <ChatWelcome ctx={ctx} />
                  ) : (
                    <ChatMessageList ctx={ctx} />
                  )}
                </div>
              </div>
              {/* ================= COMPOSER (2-Row Command Surface) ================= */}
              <ChatComposer ctx={ctx} padClassName={contentPadCls} />
            </>
          );
        })()}
      </main>

      {/* ================= STUDIO MODAL (Lazy) ================= */}
      <UiErrorBoundary
        onRecover={() => {
          setStudioOpen(false);
          setCmdOpen(false);
          setBrowserOpen(false);
          setPreviewArtifact(null);
        }}
      >
      <Suspense fallback={null}>
        {studioOpen && (
          <StudioModal
            open={studioOpen}
            initialTab={studioTab}
            onClose={() => setStudioOpen(false)}
            toast={toast}
            askConfirm={askConfirm}
            onRefreshStatus={() => {
              refreshStatus();
              loadModels();
            }}
            onOpenCompare={() => setCompareOpen(true)}
            onEffortChange={(next) => setEffort(next, false)}
            status={status}
          />
        )}
      </Suspense>

      {/* ================= COMMAND PALETTE (Ctrl+P, Lazy) ================= */}
      <Suspense fallback={null}>
        {cmdOpen && (
          <CommandPalette
            open={cmdOpen}
            onClose={() => setCmdOpen(false)}
            sessions={sessions}
            models={modelsData?.models || []}
            theme={theme}
            onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
            onNewChat={newChat}
            onOpenSession={openSession}
            onOpenStudio={openStudio}
            onActivateModel={activateModel}
            onInsertText={(txt) => {
              setInput((prev) => `${txt}${prev}`);
              setTimeout(() => inputRef.current?.focus(), 40);
            }}
            toast={toast}
          />
        )}
      </Suspense>

      {/* ================= LIVE AGENT BROWSER SPLIT-PANE (Native 60 FPS WebView2) ================= */}
      <Suspense fallback={null}>
        {browserOpen && (
          <AgentBrowserDrawer
            open={browserOpen}
            obstructed={Boolean(studioOpen || cmdOpen || previewArtifact || confirmDialog || compareOpen)}
            width={rightPaneWidth}
            onResize={setRightPaneWidth}
            refreshTick={browserRefreshTick}
            hasArtifact={Boolean(previewArtifact)}
            onSwitchToArtifact={() => {}}
            onSendPageToChat={(page) => {
              const title = String(page?.title || page?.url || "Web Sayfası").trim();
              const url = String(page?.url || "").trim();
              const txt = String(page?.text || "").trim().slice(0, 6000);
              setAttachedDocs((prev) => [
                ...prev.slice(-4),
                {
                  filename: `${title.slice(0, 40)}.web`,
                  chars: txt.length,
                  text: `URL: ${url}\n\n${txt}`,
                },
              ]);
              toast(`Sayfa sohbete eklendi: ${title.slice(0, 36)}`, "ok");
              setTimeout(() => inputRef.current?.focus(), 40);
            }}
            onClose={() => setBrowserOpen(false)}
          />
        )}
      </Suspense>

      {/* ================= MODEL COMPARE ARENA MODAL (Lazy) ================= */}
      <Suspense fallback={null}>
        {compareOpen && (
          <CompareModal
            open={compareOpen}
            onClose={() => setCompareOpen(false)}
            activeModel={activeModel}
            theme={theme}
          />
        )}
      </Suspense>

      {/* ================= RIGHT HALF-SCREEN DIFF DRAWER (Lazy) ================= */}
      <Suspense fallback={null}>
        {diffFile && (
          <DiffDrawer
            file={diffFile}
            initialMode={diffMode}
            allFiles={diffAllFiles}
            onSelectFile={(f) => setDiffFile(f)}
            onClose={() => setDiffFile(null)}
            revertedPaths={revertedPaths}
            onMarkReverted={markPathsReverted}
            theme={theme}
            toast={toast}
          />
        )}
      </Suspense>

      {/* ================= ARTIFACT PREVIEW DRAWER (Lazy) ================= */}
      <Suspense fallback={null}>
        {previewArtifact && (
          <ArtifactDrawer
            artifact={previewArtifact}
            theme={theme}
            onClose={() => setPreviewArtifact(null)}
          />
        )}
      </Suspense>
      </UiErrorBoundary>

      {/* ================= TOASTS & CONFIRM DIALOG ================= */}
      <StrataUpdateToast
        updateInfo={strataUpdate}
        visible={strataUpdateVisible}
        busy={strataUpdateBusy}
        progress={strataUpdateProgress}
        onUpdate={() => runStrataUpdateAction("update")}
        onDismiss={() => setStrataUpdateVisible(false)}
      />
      <ToastStack toasts={toasts} onDismiss={dismissToast} />
      <ConfirmDialog dialog={confirmDialog} onResolve={resolveConfirm} />
    </div>
  );
}
