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
        <CrashCard
          title="Pencere açılamadı"
          text="Sohbetin etkilenmedi. Kapatıp yeniden açmayı dene."
          detail={this.state.message}
          action="Kapat"
          onAction={() => {
            this.props.onRecover?.();
            this.setState({ hasError: false, message: "" });
          }}
        />
      );
    }
    return this.props.children;
  }
}
import { AnimatePresence, motion } from "framer-motion";
import { copyFolds } from "./utils/folds.js";
import { BUILTIN_SLASH_COMMANDS } from "./utils/appConstants.js";
import { registerConfirmHandler } from "./utils/confirmDialog.js";
import CrashCard from "./components/CrashCard.jsx";
import LiveErrorBanner from "./components/LiveErrorBanner.jsx";
import ReviewPanel from "./components/ReviewPanel.jsx";
import { api } from "./api.js";
const StudioModal = lazy(() => import("./components/StudioModal.jsx"));
const CompareModal = lazy(() => import("./components/CompareModal.jsx"));
const CommandPalette = lazy(() => import("./components/CommandPalette.jsx"));
const ArtifactDrawer = lazy(() => import("./components/ArtifactDrawer.jsx"));
const AgentBrowserDrawer = lazy(() => import("./components/AgentBrowserDrawer.jsx"));
import { ConfirmDialog, ToastStack } from "./components/Notifications.jsx";
import { useStrataUpdate } from "./hooks/useStrataUpdate.js";
import StrataUpdateCorner from "./components/StrataUpdateCorner.jsx";


import { sortSessions } from "./utils/sessionGroups.js";
import ChatSidebar from "./components/chat/ChatSidebar.jsx";
import ChatTopBar from "./components/chat/ChatTopBar.jsx";
import ChatWelcome from "./components/chat/ChatWelcome.jsx";
import CharacterIntro from "./components/chat/CharacterIntro.jsx";
import { useOpenSessionEvent } from "./hooks/useOpenSessionEvent.js";
import { useSessionCharacter } from "./hooks/useSessionCharacter.js";
import ChatMessageList from "./components/chat/ChatMessageList.jsx";
import ChatOutline from "./components/chat/ChatOutline.jsx";
import ChatComposer from "./components/chat/ChatComposer.jsx";
import OverviewPanel from "./components/chat/OverviewPanel.jsx";
import { resolveAcceptedMutationCount } from "./utils/floatingDockLayout.js";
import { clampMarks, collectFileChanges, pathKey } from "./utils/fileChanges.js";
import { useStableActions } from "./hooks/useStableActions.js";
import { useAppTelemetry } from "./hooks/useAppTelemetry.js";
import { useSessionActions } from "./hooks/useSessionActions.js";
import { useChatStream } from "./hooks/useChatStream.js";
import { useChatCommands } from "./hooks/useChatCommands.js";
import { useAttachments } from "./hooks/useAttachments.js";
import { useVoiceMic } from "./hooks/useVoiceMic.js";
import { SIDEBAR_PX, fitLayout } from "./utils/floatingDockLayout.js";

function useViewportWidth() {
  const [width, setWidth] = useState(() => window.innerWidth);
  useEffect(() => {
    const onResize = () => setWidth(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  return width;
}

export default function App() {
  const [theme, setTheme] = useState(() => {
    try {
      return localStorage.getItem("minus-theme") || "dark";
    } catch {
      return "dark";
    }
  });
  const [sbWanted, setSbWanted] = useState(true);
  // Kenar çubuğuna yer yokken açılırsa sohbetin üzerinde geçici durur.
  const [sbPeek, setSbPeek] = useState(false);
  const viewportW = useViewportWidth();
  const [status, setStatus] = useState(null);
  const [modelsData, setModelsData] = useState(null);
  const [sessions, setSessions] = useState([]);
  const [sbSearch, setSbSearch] = useState("");
  const [sbFilter, setSbFilter] = useState("all");
  const [archivedIds, setArchivedIds] = useState(() => {
    try {
      const parsed = JSON.parse(localStorage.getItem("minus_archived_sessions_v1") || "[]");
      return Array.isArray(parsed) ? parsed : [];
    } catch {
      return [];
    }
  });
  const [toasts, setToasts] = useState([]);
  const toastTimersRef = useRef(new Map());
  const toast = useCallback((msg, kind = "ok") => {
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
  }, []);
  const toggleArchiveSession = useCallback((s) => {
    if (!s?.id) return;
    setArchivedIds((prev) => {
      const exists = prev.includes(s.id);
      const next = exists ? prev.filter((x) => x !== s.id) : [s.id, ...prev];
      try {
        localStorage.setItem("minus_archived_sessions_v1", JSON.stringify(next));
      } catch {}
      toast(exists ? "Görüşme arşivden çıkarıldı." : "Görüşme arşivlendi.");
      return next;
    });
  }, [toast]);
  const [sessionId, setSessionId] = useState(null);
  const [sessionCtxById, setSessionCtxById] = useState(() => {
    try {
      const raw = JSON.parse(localStorage.getItem("minus_session_ctx_v1") || "{}");
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
      const out = {};
      for (const [k, v] of Object.entries(raw)) {
        const n = Number(v);
        if (k && Number.isFinite(n) && n > 0) out[k] = Math.round(n);
      }
      return out;
    } catch {
      return {};
    }
  });
  useEffect(() => {
    try {
      const entries = Object.entries(sessionCtxById || {}).filter(
        ([k, v]) => k && Number.isFinite(Number(v)) && Number(v) > 0
      );
      const capped = Object.fromEntries(entries.slice(-150));
      localStorage.setItem("minus_session_ctx_v1", JSON.stringify(capped));
    } catch {}
  }, [sessionCtxById]);
  const [messages, setMessages] = useState([]);
  const [todos, setTodos] = useState([]);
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
      }),
    }).catch((e) => toast(`Düşünme düzeyi modele kaydedilemedi: ${e.message}`, "err"));
  }, [modelsData, status, toast]);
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
  const [queuedItems, setQueuedItems] = useState([]);
  const [compacting, setCompacting] = useState(false);
  const [modelSwitching, setModelSwitching] = useState(false);
  const [browserOpen, setBrowserOpen] = useState(false);
  const [browserRefreshTick, setBrowserRefreshTick] = useState(0);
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
    const onToast = (e) => toast(e.detail?.message, e.detail?.kind);
    window.addEventListener("minus:toast", onToast);
    return () => {
      window.removeEventListener("minus:open-browser", onOpenBrowser);
      window.removeEventListener("minus:attach-image", onAttachImage);
      window.removeEventListener("minus:toast", onToast);
    };
  }, [toast]);
  const [previewArtifact, setPreviewArtifact] = useState(null);
  // Geri alınan dosyalar: sohbet -> dosya -> geri alındığı andaki değişiklik sırası. Sohbet yeniden açılınca da durur.
  const [revertedBySession, setRevertedBySession] = useState(() => {
    try {
      const parsed = JSON.parse(localStorage.getItem("minus_diff_reverted_v1"));
      return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
    } catch {
      return {};
    }
  });
  const [diffDismissedBySession, setDiffDismissedBySession] = useState(() => {
    try {
      const raw = localStorage.getItem("minus_diff_dismissed_v1");
      const parsed = raw ? JSON.parse(raw) : {};
      return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
    } catch {
      return {};
    }
  });
  const [compareOpen, setCompareOpen] = useState(false);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [reviewInitialPath, setReviewInitialPath] = useState(null);
  const [overviewOpen, setOverviewOpenState] = useState(() => {
    try {
      return localStorage.getItem("minus_overview_open_v1") !== "0";
    } catch {
      return true;
    }
  });
  const toggleOverviewOpen = useCallback(() => {
    setOverviewOpenState((prev) => {
      const next = !prev;
      try {
        localStorage.setItem("minus_overview_open_v1", next ? "1" : "0");
      } catch {}
      return next;
    });
  }, []);

  const openReviewPanel = (focusPath = null) => {
    setBrowserOpen(false);
    setPreviewArtifact(null);
    setReviewInitialPath(focusPath || null);
    setReviewOpen(true);
  };

  useEffect(() => {
    if (browserOpen) {
      setReviewOpen(false);
    }
  }, [browserOpen]);

  useEffect(() => {
    if (previewArtifact) {
      setReviewOpen(false);
    }
  }, [previewArtifact]);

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
  };
  const onMessagesCut = (sid, kept) => {
    const marks = clampMarks(resolveAcceptedMutationCount(diffDismissedBySession?.[sid]), revertedBySession[sid], kept);
    const store = (setter, name, value) =>
      setter((prev) => {
        if (!prev?.[sid]) return prev;
        const next = { ...prev, [sid]: value };
        try {
          localStorage.setItem(name, JSON.stringify(next));
        } catch {}
        return next;
      });
    store(setDiffDismissedBySession, "minus_diff_dismissed_v1", { acceptedCount: marks.accepted, sig: "" });
    store(setRevertedBySession, "minus_diff_reverted_v1", marks.reverted);
  };
  const markPathsReverted = (paths) => {
    if (!Array.isArray(paths) || !paths.length) return;
    const key = sessionId || "__none__";
    setRevertedBySession((prev) => {
      const next = { ...prev, [key]: { ...prev[key], ...Object.fromEntries(paths.map((p) => [pathKey(p), fileSummary.totalMutations])) } };
      try {
        localStorage.setItem("minus_diff_reverted_v1", JSON.stringify(next));
      } catch {}
      return next;
    });
  };
  useEffect(() => {
    setReviewOpen(false);
    setReviewInitialPath(null);
  }, [sessionId]);
  const [rightPaneWidth, setRightPaneWidth] = useState(520);
  const [reviewWidth, setReviewWidth] = useState(0);
  const [artifactWidth, setArtifactWidth] = useState(0);
  const layout = fitLayout({
    viewportW,
    sidebarOpen: sbWanted,
    paneWidth: previewArtifact ? artifactWidth || 540 : browserOpen ? rightPaneWidth : reviewOpen ? reviewWidth || 540 : 0,
  });
  const sbOpen = sbWanted && layout.sidebarFits;
  const sidebarFits = layout.sidebarFits;
  const setSbOpen = useCallback(
    (open) => {
      if (sidebarFits) setSbWanted(open);
      else setSbPeek(open);
    },
    [sidebarFits]
  );
  useEffect(() => setSbPeek(false), [sidebarFits, sessionId]);
  const [atOpen, setAtOpen] = useState(false);
  const [atQuery, setAtQuery] = useState("");
  const [atFiles, setAtFiles] = useState([]);
  const [atIdx, setAtIdx] = useState(0);
  const [listening, setListening] = useState(false);
  const inputTextRef = useRef(input);
  useEffect(() => {
    inputTextRef.current = input;
  }, [input]);
  const [cmdOpen, setCmdOpen] = useState(false);
  const modelPopRef = useRef(null);
  const svcPopRef = useRef(null);
  const slashPopRef = useRef(null);
  const slashBtnRef = useRef(null);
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
  const [slashOpen, setSlashOpen] = useState(false);
  const [slashIdx, setSlashIdx] = useState(0);
  const slashNavByKeyRef = useRef(false);
  const [renamingId, setRenamingId] = useState(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDialog, setConfirmDialog] = useState(null);
  const confirmResolverRef = useRef(null);
  const [dragOver, setDragOver] = useState(false);
  useEffect(() => {
    if (!dragOver) return;
    const clear = () => setDragOver(false);
    const onKey = (e) => {
      if (e.key === "Escape") clear();
    };
    const onMouseMove = (e) => {
      if (e.buttons === 0) clear();
    };
    window.addEventListener("dragend", clear, true);
    window.addEventListener("drop", clear, true);
    window.addEventListener("blur", clear);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", clear, true);
    window.addEventListener("mousemove", onMouseMove, true);
    document.addEventListener("visibilitychange", clear);
    return () => {
      window.removeEventListener("dragend", clear, true);
      window.removeEventListener("drop", clear, true);
      window.removeEventListener("blur", clear);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", clear, true);
      window.removeEventListener("mousemove", onMouseMove, true);
      document.removeEventListener("visibilitychange", clear);
    };
  }, [dragOver]);
  const [studioOpen, setStudioOpen] = useState(false);
  // Stüdyo ilk açılıştan sonra bellekte kalır; Esc ya da dışarı tıklama yazılmış notu ve ayarı silmez.
  const [studioMounted, setStudioMounted] = useState(studioOpen);
  if (studioOpen && !studioMounted) setStudioMounted(true);
  const [studioTab, setStudioTab] = useState("models");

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
    // Masaüstü penceresi de temayı bilir: çerçeve ve tarayıcıdaki siteler aynı renk tercihine geçer.
    window.ipc?.postMessage(`theme:${theme === "light" ? "light" : "dark"}`);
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


  const askConfirm = useCallback(
    (opts) =>
      new Promise((resolve) => {
        if (confirmResolverRef.current) {
          confirmResolverRef.current(false);
        }
        confirmResolverRef.current = resolve;
        setConfirmDialog(opts);
      }),
    []
  );

  useEffect(() => {
    registerConfirmHandler(askConfirm);
    return () => registerConfirmHandler(null);
  }, [askConfirm]);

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

  const insertText = (txt) => {
    setInput((prev) => `${txt}${prev}`);
    setTimeout(() => inputRef.current?.focus(), 40);
  };

  const openStudio = (tab = "models") => {
    setStudioTab(tab);
    setStudioOpen(true);
  };

  const {
    refreshStatus, loadSessions, loadModels, scrollToBottom,
    atBottomRef, showScrollDown,
  } = useAppTelemetry({
    sbSearch, setStatus, setSessions, setModelsData,
    setSlots, setLiveMetrics, setSessionCtxById,
    setRunningSessionIds, setCompletedUnreadIds, toast,
    activeSessionRef, streamingRef, slotSampleRef, didMountSearchRef,
    scrollRef, chatContentRef, modelPopOpen, setModelPopOpen, modelPopRef,
    svcPopOpen, setSvcPopOpen, svcPopRef,
    slashOpen, setSlashOpen, slashPopRef, slashBtnRef,
    setStudioOpen, setCmdOpen,
    newChat: () => newChatRef.current?.(),
    openSession: (id) => openSessionRef.current?.(id),
    messages,
    setAtOpen,
    slashNavByKeyRef,
    inputRef, setPreviewArtifact, setRenamingId,
    slashIdx, streaming, turnRef,
  });

  const strataUpdate = useStrataUpdate({
    toast,
    streaming,
    cardVisible: layout.chatVisible && !studioOpen,
    onChanged: () => {
      refreshStatus();
      loadModels();
    },
  });

  const {
    newChat, openSession, deleteSession, toggleStarSession,
    startRenameSession, cancelRenameSession, commitRenameSession, exportChatMarkdown,
    startEditMessage, cancelEditMessage, rewindMessage,
    saveEditAndResend, regenerateFromAssistant, quickSvc, activateModel,
  } = useSessionActions({
    sessionId, setSessionId, sessions, setSessions,
    messages, setMessages, setInput, setAttachUrl, setAttachedDocs, onMessagesCut,
    setTokenMeta, streaming, setStreaming, setEditingIdx, setEditDraft,
    setRenamingId, setRenameDraft, setModelSwitching,
    setSessionCtxById, setLatestCheckpoint, setQueuedItems, setAtOpen,
    abortRef, streamingRef, activeSessionRef, atBottomRef, inputRef,
    resetTurnMetrics, loadSessions, loadModels, refreshStatus,
    sendMessageRef, toast, askConfirm, editDraft, renameDraft,
  });
  newChatRef.current = newChat;
  useOpenSessionEvent((id) => {
    setStudioOpen(false);
    openSession(id);
    loadSessions();
  });
  openSessionRef.current = openSession;
  const { character, busy: characterBusy, pick: pickCharacter } = useSessionCharacter({ sessionId, empty: messages.length === 0, newChat, toast });

  const { runCompactSession, runBuiltinSlashCommand } = useChatCommands({
    sessionId, activeSessionRef, compacting, setCompacting,
    setTheme, setSessionCtxById,
    newChat, openSession, openStudio, loadSessions, exportChatMarkdown,
    toast,
    effort, messages, setEffort, streaming,
  });

  const { sendMessage, stopStream, steerMessage } = useChatStream({
    status,
    input, setInput, attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
    streaming, setStreaming, sessionId, setSessionId, setSessions,
    messages, setMessages, setTokenMeta, setSessionCtxById, setQueuedItems,
    setBrowserOpen, setBrowserRefreshTick, setSlashOpen, setAtOpen,
    setTodos,
    effort,
    abortRef, streamingRef, activeSessionRef, atBottomRef, autoSpeakRef, turnRef, inputRef, sendMessageRef,
    compactingRef, modelLoadingRef, enqueuePromptRef,
    resetTurnMetrics, loadSessions, toast, runBuiltinSlashCommand,
  });
  sendMessageRef.current = sendMessage;

  // Her sohbetin kendi ayrı ajan planı vardır; sohbet değiştiğinde yalnızca o sohbetin aktif planı yüklenir.
  useEffect(() => {
    setTodos([]);
    if (!sessionId) return;
    let cancelled = false;
    api(`/api/todos?session_id=${encodeURIComponent(sessionId)}`)
      .then((d) => {
        if (cancelled) return;
        const list = Array.isArray(d?.todos) ? d.todos : [];
        const hasPending = list.some((it) => String(it.durum || "").toLowerCase() !== "bitti");
        if (hasPending) {
          setTodos(list);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  const clearAllTodos = async () => {
    const reqSid = activeSessionRef.current || sessionId;
    let prevTodos = [];
    setTodos((prev) => {
      prevTodos = prev;
      return [];
    });
    try {
      await api("/api/todos/clear", {
        method: "POST",
        body: JSON.stringify({ only_completed: false, session_id: reqSid || undefined }),
      });
      toast("Plan temizlendi.");
    } catch (e) {
      if ((activeSessionRef.current || sessionId) === reqSid) {
        setTodos(prevTodos);
      }
      toast(`Plan temizlenemedi: ${e.message}`, "err");
    }
  };

  const {
    attachImageFile, attachAnyFile, pickWorkspaceFile,
    enqueuePrompt, cancelQueuedPrompt,
  } = useAttachments({

    sessionId, activeSessionRef, setSessionId, setSessionCtxById, loadSessions, setQueuedItems,
    attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
    atOpen, atQuery, setAtFiles, setAtOpen, setAtIdx, setAtQuery,
    setInput, inputRef, compactingRef, modelLoadingRef,
    onEnqueuedDuringBusy: () => {
      pendingBusyDrainRef.current = true;
    },
    toast,
  });
  enqueuePromptRef.current = enqueuePrompt;

  const { toggleMic } = useVoiceMic({
    listening, setListening,
    streamingRef, inputTextRef, sendMessageRef, activeSessionRef, setInput,
    sendMessage, enqueuePrompt, toast,
  });
  const { archivedCount, starredCount, visibleSessions } = useMemo(() => {
    const archived = new Set(archivedIds);
    const open = sessions.filter((s) => !archived.has(s.id));
    const starred = open.filter((s) => s.starred);
    const list = sbFilter === "archived" ? sessions.filter((s) => archived.has(s.id)) : sbFilter === "starred" ? starred : open;
    return { archivedCount: sessions.length - open.length, starredCount: starred.length, visibleSessions: sortSessions(list) };
  }, [sessions, sbFilter, archivedIds]);

  const activeSession = sessions.find((s) => s.id === sessionId) || null;
  const activeModel = status?.active?.model || "Model yükleniyor…";
  const activeCtx = status?.active?.cloud_provider
    ? (Number(status?.active?.context_size || 0) || 128000)
    : (Number(slots?.n_ctx || 0) || status?.active?.context_size || 262144);
  const currentSessionCtx = sessionId ? sessionCtxById[sessionId] || 0 : 0;
  const rightDrawerOpen = Boolean(browserOpen || reviewOpen || previewArtifact);
  const acceptedCount = resolveAcceptedMutationCount(diffDismissedBySession?.[sessionId || "__none__"]);
  const reverted = revertedBySession[sessionId || "__none__"];
  const fileSummary = useMemo(
    () => collectFileChanges(messages, { skip: acceptedCount, reverted }),
    [messages, acceptedCount, reverted]
  );
  const allSessionFileSummary = useMemo(
    () => collectFileChanges(messages, { reverted }),
    [messages, reverted]
  );
  const llamaUp = Boolean(status?.services?.llama?.running);
  const strataUp = Boolean(status?.services?.strata?.running);
  const modelUp = llamaUp || strataUp;
  const cloudActive = Boolean(status?.active?.cloud_provider);
  const modelReady = modelUp || cloudActive;
  const strataStarting = Boolean(status?.services?.strata?.starting);
  const strataNotReady = Boolean(status?.services?.strata?.running && status?.services?.strata?.ready === false);
  const modelLoading = Boolean(
    modelSwitching ||
    (!cloudActive && (
      status?.services?.model_loading ||
      strataUpdate.active ||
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
        if (activeSessionRef.current !== targetSid) {
          busyDrainInFlightRef.current = false;
          return;
        }
        const nextContent = qRes?.item?.content;
        if (nextContent) {
          setQueuedItems((prev) => prev.filter((it) => it.id !== qRes.item.id));
          toast("Sıradaki mesaj gönderiliyor.");
          setTimeout(() => {
            try {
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
                  .catch(() => {
                    if (activeSessionRef.current === targetSid) {
                      setInput((prev) => prev || nextContent);
                    }
                    toast("Mesaj gönderilemedi, metin kutusuna geri kondu.", "err");
                  });
              }
            } finally {
              busyDrainInFlightRef.current = false;
            }
          }, 120);
        } else {
          busyDrainInFlightRef.current = false;
        }
      })
      .catch(() => {
        busyDrainInFlightRef.current = false;
      });
  }, [compacting, modelLoading, streaming, sessionId, queuedItems.length, toast]);
  const activeEngineLabel = status?.active?.cloud_provider
    ? (status.active.cloud_name || status.active.cloud_provider)
    : (strataUp ? "Strata" : llamaUp ? "GGUF" : "");
  const activeMissing = (modelsData?.models || []).some(
    (m) => m.in_ini === activeModel && m.missing_on_disk
  );
  const slashQuery = input.startsWith("/") ? input.slice(1).split(/\s+/)[0].toLowerCase() : "";
  const filteredCommands = useMemo(
    () =>
      BUILTIN_SLASH_COMMANDS.filter(
        (c) =>
          !slashQuery ||
          String(c.key || "").toLowerCase().includes(slashQuery) ||
          String(c.desc || "").toLowerCase().includes(slashQuery)
      ),
    [slashQuery]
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
        copyFolds(sid, res.id);
        await loadSessions();
        await openSession(res.id);
        toast(`Yeni sohbet dalı açıldı: ${res.title || "[Dal]"}`);
      } else {
        toast(res?.error || "Dallandırma başarısız.", "err");
      }
    } catch (e) {
      toast(`Sohbet dalı açılamadı: ${e.message}`, "err");
    }
  };

  const handleResumeCheckpoint = useCallback(async () => {
    const sid = activeSessionRef.current || sessionId;
    if (!sid || streamingRef.current) return;
    try {
      const res = await api(`/api/sessions/${encodeURIComponent(sid)}/resume`, {
        method: "POST",
      });
      if (res?.ok && res?.resume_prompt) {
        setLatestCheckpoint(null);
        sendMessageRef.current?.(res.resume_prompt);
      } else {
        toast?.(res?.error || "Checkpoint devam ettirilemedi.", "err");
      }
    } catch (e) {
      toast?.(e?.message || "Checkpoint devam ettirilemedi.", "err");
    }
  }, [sessionId, toast]);

  const actions = useStableActions({
    activateModel, attachAnyFile, attachImageFile, cancelEditMessage, cancelQueuedPrompt,
    cancelRenameSession, commitRenameSession, deleteSession, enqueuePrompt, exportChatMarkdown,
    forkFromMessage, loadModels, newChat, openReviewPanel, openSession, openStudio, pickCharacter, pickWorkspaceFile,
    quickSvc, regenerateFromAssistant, rewindMessage, runBuiltinSlashCommand, runCompactSession,
    saveEditAndResend, scrollToBottom, sendMessage, setEffort, startEditMessage, startRenameSession,
    steerMessage, stopStream, toast, toggleArchiveSession, toggleAutoSpeak, toggleMic, toggleOverviewOpen,
    toggleStarSession,
  });
  const ctx = useMemo(() => ({
    ...actions,
    activeCtx, activeEngineLabel, activeMissing, activeModel, activeSession, modelReady, archivedCount,
    archivedIds, atFiles, atIdx, atOpen, attachedDocs, attachUrl, autoSpeak, browserOpen, character, characterBusy, compacting,
    completedUnreadIds, currentSessionCtx, dragOver, editDraft, editingIdx, effort, fileRef,
    filteredCommands, greeting, input, inputRef, listening, liveMetrics, llamaUp, messages, modelLoading,
    modelPopOpen, modelPopRef, modelsData, modelUp, overviewOpen, previewArtifact, queuedItems,
    renameDraft, renamingId, reviewOpen, runningSessionIds, sbFilter, sbOpen, sbPeek, sbSearch, sessionId,
    sessions, setAtIdx, setAtOpen, setAtQuery, setAttachedDocs, setAttachUrl, setBrowserOpen, setCmdOpen,
    setEditDraft, setInput, setModelPopOpen, setPreviewArtifact, setRenameDraft, setSbFilter, setSbOpen,
    setSbSearch, setSlashIdx, setSlashOpen, setSvcPopOpen, setTheme, showScrollDown, slashIdx,
    slashNavByKeyRef, slashOpen, slashPopRef, slots, starredCount, status, strataUp, strataUpdating: strataUpdate.active, showStrataUpdate: strataUpdate.show, streaming,
    svcPopOpen, svcPopRef, theme, tokenMeta, visibleSessions,
  }), [
    actions,
    activeCtx, activeEngineLabel, activeMissing, activeModel, activeSession, modelReady, archivedCount,
    archivedIds, atFiles, atIdx, atOpen, attachedDocs, attachUrl, autoSpeak, browserOpen, character, characterBusy, compacting,
    completedUnreadIds, currentSessionCtx, dragOver, editDraft, editingIdx, effort,
    filteredCommands, greeting, input, listening, liveMetrics, llamaUp, messages, modelLoading,
    modelPopOpen, modelsData, modelUp, overviewOpen, previewArtifact, queuedItems, renameDraft,
    renamingId, reviewOpen, runningSessionIds, sbFilter, sbOpen, sbPeek, sbSearch, sessionId, sessions, setSbOpen,
    showScrollDown, slashIdx, slashOpen, slots, starredCount, status, strataUp, strataUpdate.active, strataUpdate.show, streaming, svcPopOpen,
    theme, tokenMeta, visibleSessions,
  ]);
  return (
    <div className="flex h-dvh w-screen app-glass-bg text-[var(--text-primary)] overflow-hidden">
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
          if (!e.currentTarget.contains(e.relatedTarget)) {
            setDragOver(false);
          }
        }}
        onDrop={(e) => {
          e.preventDefault();
          setDragOver(false);
          const files = Array.from(e.dataTransfer?.files || []);
          for (const f of files) attachAnyFile(f);
        }}
        className={`flex-1 flex-col min-w-0 h-dvh relative ${layout.chatVisible ? "flex" : "hidden"}`}
      >
        <ChatTopBar ctx={ctx} />
        <LiveErrorBanner
          onSendErrorToAgent={(report) => {
            setInput(report);
            toast("Hata mesaj kutusuna yazıldı, Enter ile gönderebilirsin.");
            setTimeout(() => inputRef.current?.focus(), 40);
          }}
        />
        {(() => {
          const home = messages.length === 0;
          const canvasW = viewportW - (sbOpen ? SIDEBAR_PX : 8) - 10;
          const overviewVisible = overviewOpen && !home && !rightDrawerOpen && canvasW >= 760;
          // Açık güncelleme kartı mesaj kutusunun sağındaki sütuna girer, sohbet sola kayar; genel bakış da aynı sütundadır.
          const cardInColumn = strataUpdate.wanted && !strataUpdate.mini && !rightDrawerOpen && canvasW >= 900;
          const sideColumn = overviewVisible || cardInColumn;
          const updateCorner = (place) => (
            <StrataUpdateCorner place={place} tight={!sideColumn && !strataUpdate.mini} strata={strataUpdate} modelUp={strataUp} cloud={cloudActive} onStartModel={() => quickSvc("strata", "start")} />
          );
          return (
            <>
              <div className={`@container flex-1 min-h-0 flex relative bg-[var(--bg-canvas)] rounded-[14px] border border-[var(--border-subtle)] mb-2 mr-2 ${sbOpen ? "" : "ml-2"} overflow-hidden`}>
                {/* Sol/Orta Sohbet Akışı + Mesaj Kutusu */}
                <div className="@container flex-1 min-w-0 flex flex-col relative">
                  <ChatOutline messages={messages} scrollRef={scrollRef} hidden={rightDrawerOpen} />
                  {/* ================= CHAT STREAM ================= */}
                  {!home && <div className="chat-fade" aria-hidden="true" />}
                  <div
                    ref={scrollRef}
                    data-home={home || undefined}
                    className={`flex-1 overflow-y-auto [scrollbar-gutter:stable] px-4 ${home ? "@2xl:px-6 py-6" : "@2xl:pl-11 @2xl:pr-6 pt-5 pb-10"}`}
                  >
                    <div
                      ref={chatContentRef}
                      className="chat-col flex flex-col gap-5 min-h-full"
                    >
                      <CharacterIntro character={character} empty={messages.length === 0}>
                        {messages.length === 0 ? <ChatWelcome ctx={ctx} /> : <ChatMessageList ctx={ctx} />}
                      </CharacterIntro>
                    </div>
                  </div>
                  {/* ================= COMPOSER (Antigravity Command Surface) ================= */}
                  <ChatComposer
                    ctx={ctx}
                    padClassName={home ? "px-4 @2xl:px-6" : "px-4 @2xl:pl-11 @2xl:pr-6 chat-gutter"}
                    corner={sideColumn ? null : updateCorner("dock")}
                  />
                </div>

                {/* Sağ sütun: genel bakış ve güncelleme kartı. Sohbetin üstüne binmez, başka sağ panel açılınca gizlenir. */}
                {sideColumn && (
                  <div className="overview-col">
                    {overviewVisible && <OverviewPanel
                      hidden={rightDrawerOpen}
                      theme={theme}
                      sessionId={sessionId}
                      messages={messages}
                      todos={todos}
                      streaming={streaming}
                      fileSummary={fileSummary}
                      character={character}
                      goalSummary={activeSession?.goal_summary || ""}
                      goalConstraints={activeSession?.constraints || []}
                      latestCheckpoint={latestCheckpoint}
                      onResumeCheckpoint={handleResumeCheckpoint}
                      onOpenReview={(focusPath = null) => openReviewPanel(focusPath)}
                      onClearTodos={clearAllTodos}
                      onAcceptAllChanges={onAcceptOrDismissDiff}
                      toast={toast}
                    />}
                    {updateCorner("side")}
                  </div>
                )}
              </div>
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
        {studioMounted && (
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
            strataUpdate={strataUpdate}
            onPollStatus={refreshStatus}
            theme={theme}
            onThemeChange={setTheme}
            autoSpeak={autoSpeak}
            onToggleAutoSpeak={toggleAutoSpeak}
            onInsertText={insertText}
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
            onInsertText={insertText}
            toast={toast}
          />
        )}
      </Suspense>

      {/* ================= LIVE AGENT BROWSER SPLIT-PANE (Native 60 FPS WebView2) ================= */}
      <Suspense fallback={null}>
        {browserOpen && (
          <AgentBrowserDrawer
            open={!previewArtifact}
            obstructed={Boolean(studioOpen || cmdOpen || confirmDialog || compareOpen)}
            width={layout.paneWidth}
            onResize={setRightPaneWidth}
            refreshTick={browserRefreshTick}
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
            models={modelsData?.models}
            onOpenCloud={() => {
              setCompareOpen(false);
              openStudio("cloud");
            }}
            theme={theme}
          />
        )}
      </Suspense>

      {/* ================= RIGHT ANTIGRAVITY REVIEW PANEL ================= */}
      {reviewOpen && (
        <ReviewPanel
          files={fileSummary.files}
          allSessionFiles={allSessionFileSummary.files}
          initialExpandedPath={reviewInitialPath}
          revertedFiles={allSessionFileSummary.reverted}
          askConfirm={askConfirm}
          onMarkReverted={markPathsReverted}
          onAcceptAll={onAcceptOrDismissDiff}
          totalMutations={fileSummary.totalMutations}
          signature={fileSummary.signature}
          width={layout.paneWidth}
          onWidthWanted={setReviewWidth}
          streaming={streaming}
          theme={theme}
          onClose={() => setReviewOpen(false)}
          toast={toast}
        />
      )}

      {/* ================= ARTIFACT PREVIEW DRAWER (Lazy) ================= */}
      <Suspense fallback={null}>
        {previewArtifact && (
          <ArtifactDrawer
            artifact={previewArtifact}
            theme={theme}
            width={layout.paneWidth}
            onWidthWanted={setArtifactWidth}
            onClose={() => setPreviewArtifact(null)}
          />
        )}
      </Suspense>
      </UiErrorBoundary>

      {/* ================= TOASTS & CONFIRM DIALOG ================= */}
      <ToastStack toasts={toasts} onDismiss={dismissToast} />
      <ConfirmDialog dialog={confirmDialog} onResolve={resolveConfirm} />
    </div>
  );
}
