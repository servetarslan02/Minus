import { useState, useRef, useEffect } from 'react';
import { useAutoSpeak } from '../chat/useAutoSpeak.js';
import { useConfirm } from './useConfirm.js';
import { useDragOver } from '../chat/useDragOver.js';

// Açılır pencereler, akış ve stüdyo durumu.
export function useUiState({ input, sessionId }) {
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
  const { autoSpeak, autoSpeakRef, toggleAutoSpeak } = useAutoSpeak(sessionId);
  const [streaming, setStreaming] = useState(false);
  const [runningSessionIds, setRunningSessionIds] = useState([]);
  const [completedUnreadIds, setCompletedUnreadIds] = useState([]);
  const [modelPopOpen, setModelPopOpen] = useState(false);
  const [svcPopOpen, setSvcPopOpen] = useState(false);
  const [slashOpen, setSlashOpen] = useState(false);
  const [slashIdx, setSlashIdx] = useState(0);
  const slashNavByKeyRef = useRef(false);
  const [renamingId, setRenamingId] = useState(null);
  const [renameDraft, setRenameDraft] = useState("");
  const { confirmDialog, askConfirm, resolveConfirm } = useConfirm();
  const [dragOver, setDragOver] = useDragOver();
  const [studioOpen, setStudioOpen] = useState(false);
  // Stüdyo ilk açılıştan sonra bellekte kalır; Esc ya da dışarı tıklama yazılmış notu ve ayarı silmez.
  const [studioMounted, setStudioMounted] = useState(studioOpen);
  if (studioOpen && !studioMounted) setStudioMounted(true);
  const [studioTab, setStudioTab] = useState("models");

  // Merkezi slot & canlı okuma/yazma metrikleri (tek polling döngüsü)
  const [slots, setSlots] = useState(null);
  return {
    streaming, setCompletedUnreadIds, setStudioTab, setStudioOpen, setSlots, setRunningSessionIds,
    modelPopOpen, setModelPopOpen, modelPopRef, svcPopOpen, setSvcPopOpen, svcPopRef, slashOpen,
    setSlashOpen, slashPopRef, slashBtnRef, setCmdOpen, setAtOpen, slashNavByKeyRef, setRenamingId,
    slashIdx, studioOpen, setStreaming, setRenameDraft, setLatestCheckpoint, askConfirm, renameDraft,
    autoSpeakRef, atOpen, atQuery, setAtFiles, setAtIdx, setAtQuery, listening, setListening,
    inputTextRef, slots, toggleAutoSpeak, atFiles, atIdx, autoSpeak, completedUnreadIds, dragOver,
    renamingId, runningSessionIds, setSlashIdx, setDragOver, latestCheckpoint, studioMounted, studioTab,
    cmdOpen, confirmDialog, resolveConfirm,
  };
}
