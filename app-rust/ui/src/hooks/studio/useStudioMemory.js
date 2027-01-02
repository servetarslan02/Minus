import { useState, useRef, useMemo } from 'react';
import { api } from '../../api.js';
import { useMemoryEdits } from './useMemoryEdits.js';
import { useMemoryMaintenance } from './useMemoryMaintenance.js';

// Stüdyonun hafıza sayfası.
export function useStudioMemory({ setBusy, toast, confirmAction }) {
  const [memData, setMemData] = useState(null);
  const [memQ, setMemQ] = useState("");
  const [memCat, setMemCat] = useState("");
  const [memArchived, setMemArchived] = useState(false);
  const [selectedMems, setSelectedMems] = useState([]);
  const [newMem, setNewMem] = useState({ category: "genel", content: "", keywords: "" });

  const memReqSeqRef = useRef(0);

  const loadMemory = async (announce = false) => {
    const seq = ++memReqSeqRef.current;
    setBusy("memory", true);
    try {
      const d = await api(
        `/api/memory?q=${encodeURIComponent(memQ)}&category=${encodeURIComponent(memCat)}&limit=200&status=${memArchived ? "archived" : "active"}`
      );
      if (seq !== memReqSeqRef.current) return;
      setMemData(d);
      const ids = new Set((d.items || d.memories || []).map((x) => x.id));
      setSelectedMems((prev) => prev.filter((id) => ids.has(id)));
      if (announce) toast(`${(d.items || d.memories || []).length} hafıza kaydı okundu.`);
    } catch (e) {
      if (seq === memReqSeqRef.current) toast(e.message, "err");
    } finally {
      if (seq === memReqSeqRef.current) setBusy("memory", false);
    }
  };

  const { addMemory, delMemory, archiveMemory } = useMemoryEdits({ newMem, toast, setBusy, setNewMem, loadMemory, confirmAction, setSelectedMems });

  const { bulkDeleteMems, backupMemory, pruneMemory } = useMemoryMaintenance({ selectedMems, confirmAction, setBusy, toast, setSelectedMems, loadMemory });

  // =================== COMPUTED ===================
  const memList = useMemo(() => memData?.items || memData?.memories || [], [memData]);
  const memCategories = useMemo(() => {
    const set = new Set(["genel", "tercih", "proje", "sistem", "kod"]);
    (memData?.categories || []).forEach((c) => {
      const label = typeof c === "string" ? c : c?.category || c?.name || "";
      if (label) set.add(String(label));
    });
    memList.forEach((m) => {
      if (typeof m?.category === "string" && m.category) set.add(m.category);
    });
    return Array.from(set);
  }, [memData, memList]);
  return {
    memData, memList, memCategories, memQ, setMemQ, memCat, setMemCat, memArchived, setMemArchived,
    selectedMems, setSelectedMems, newMem, setNewMem, loadMemory, addMemory, delMemory, archiveMemory,
    bulkDeleteMems, backupMemory, pruneMemory,
  };
}
