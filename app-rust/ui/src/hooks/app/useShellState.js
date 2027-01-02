import { useRef, useState, useEffect } from 'react';
import { readStored, writeStored } from '../../utils/app/storage.js';
import { useViewportWidth } from '../../useViewportWidth.js';
import { useToasts } from './useToasts.js';
import { useArchivedSessions } from '../session/useArchivedSessions.js';
import { useSessionCtxStore } from '../session/useSessionCtxStore.js';
import { useEffort } from '../engine/useEffort.js';

// Ekranın ilk durumu: ortak başvurular, tema ve sohbet alanları.
export function useShellState() {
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
  const [theme, setTheme] = useState(() => {
    return readStored("minus-theme", "dark");
  });
  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    // Masaüstü penceresi de temayı bilir: çerçeve ve tarayıcıdaki siteler aynı renk tercihine geçer.
    window.ipc?.postMessage(`theme:${theme === "light" ? "light" : "dark"}`);
    writeStored("minus-theme", theme);
  }, [theme]);
  const [sbWanted, setSbWanted] = useState(true);
  // Kenar çubuğuna yer yokken açılırsa sohbetin üzerinde geçici durur.
  const [sbPeek, setSbPeek] = useState(false);
  const viewportW = useViewportWidth();
  const [status, setStatus] = useState(null);
  const [modelsData, setModelsData] = useState(null);
  const [sessions, setSessions] = useState([]);
  const [sbSearch, setSbSearch] = useState("");
  const [sbFilter, setSbFilter] = useState("all");
  const { toasts, toast, dismissToast } = useToasts();
  const { archivedIds, toggleArchiveSession } = useArchivedSessions(toast);
  const [sessionId, setSessionId] = useState(null);
  const [sessionCtxById, setSessionCtxById] = useSessionCtxStore();
  const [messages, setMessages] = useState([]);
  const [editingIdx, setEditingIdx] = useState(null);
  const [editDraft, setEditDraft] = useState("");
  const [input, setInput] = useState("");
  const { effort, setEffort } = useEffort({ modelsData, status, toast });
  const [attachUrl, setAttachUrl] = useState("");
  const [attachedDocs, setAttachedDocs] = useState([]);
  const [queuedItems, setQueuedItems] = useState([]);
  const [compacting, setCompacting] = useState(false);
  const [modelSwitching, setModelSwitching] = useState(false);
  const [browserOpen, setBrowserOpen] = useState(false);
  const [browserRefreshTick, setBrowserRefreshTick] = useState(0);
  return {
    setBrowserOpen, setBrowserRefreshTick, setAttachUrl, toast, inputRef, sessionId, messages,
    browserOpen, viewportW, sbWanted, setSbWanted, setSbPeek, input, activeSessionRef, streamingRef,
    slotSampleRef, turnRef, compacting, setInput, sbSearch, setStatus, setSessions, setModelsData,
    setSessionCtxById, didMountSearchRef, scrollRef, chatContentRef, setSessionId, sessions, setMessages,
    setAttachedDocs, setEditingIdx, setEditDraft, setModelSwitching, setQueuedItems, abortRef, editDraft,
    setCompacting, setTheme, effort, setEffort, status, attachUrl, attachedDocs, archivedIds, sbFilter,
    sessionCtxById, modelSwitching, queuedItems, modelsData, toggleArchiveSession, editingIdx, fileRef,
    sbPeek, setSbFilter, setSbSearch, theme, browserRefreshTick, toasts, dismissToast,
  };
}
