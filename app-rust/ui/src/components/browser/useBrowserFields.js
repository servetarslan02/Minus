import { useState, useRef, useCallback, useEffect } from 'react';
import { readStored, readStoredJson } from '../../utils/app/storage.js';

// Panelin durum alanları ve ortak başvuruları.
export function useBrowserFields({ width }) {
  const [urlInput, setUrlInput] = useState("");
  const [tabs, setTabs] = useState([]);
  const [extracting, setExtracting] = useState(false);
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [findOpen, setFindOpen] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const [resizing, setResizing] = useState(false);
  const [findQuery, setFindQuery] = useState("");
  const [zoomPct, setZoomPct] = useState(100);
  const [expanded, setExpanded] = useState(false);
  const [urlFocused, setUrlFocused] = useState(false);
  const [agentAction, setAgentAction] = useState(null);
  const [savingRag, setSavingRag] = useState(false);
  const [ragSavedMsg, setRagSavedMsg] = useState("");
  const [browserErr, setBrowserErr] = useState("");
  const closedTabsRef = useRef([]);
  const [engine, setEngine] = useState(() => {
    return readStored("minus-search-engine", "ddg");
  });
  const [bookmarks, setBookmarks] = useState(() => {
    const parsed = readStoredJson("minus-browser-bookmarks", []);
      return Array.isArray(parsed) ? parsed : [];
  });
  const [historyList, setHistoryList] = useState(() => {
    const parsed = readStoredJson("minus-browser-history", []);
      return Array.isArray(parsed) ? parsed : [];
  });

  const hostRef = useRef(null);
  const activeTabRef = useRef(null);
  const urlInputRef = useRef(null);
  const findInputRef = useRef(null);
  const savedWidthRef = useRef(width);
  const draggingRef = useRef(false);
  const timersRef = useRef(new Set());
  const schedule = useCallback((fn, ms) => {
    const id = setTimeout(() => {
      timersRef.current.delete(id);
      fn();
    }, ms);
    timersRef.current.add(id);
    return id;
  }, []);
  useEffect(() => () => {
    timersRef.current.forEach((id) => clearTimeout(id));
    timersRef.current.clear();
  }, []);
  return {
    tabs, urlInput, bookmarks, activeTabRef, setHistoryList, setUrlInput, setTabs, setAgentAction,
    setBrowserErr, hostRef, schedule, draggingRef, setResizing, setExpanded, setUrlFocused, engine,
    extracting, setExtracting, setMoreOpen, savingRag, setSavingRag, setRagSavedMsg, setBookmarks,
    setEngine, expanded, savedWidthRef, zoomPct, setZoomPct, closedTabsRef, urlInputRef, setFindOpen,
    findInputRef, urlFocused, historyList, resizing, moreOpen, setCopiedUrl, copiedUrl, ragSavedMsg,
    findOpen, findQuery, setFindQuery, agentAction, browserErr,
  };
}
