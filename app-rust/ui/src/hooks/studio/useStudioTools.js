import { useState, useRef } from 'react';
import { api } from '../../api.js';

// Stüdyonun araçlar sayfası.
export function useStudioTools({ setBusy, toast }) {
  const [mcps, setMcps] = useState([]);
  const [selectedMcps, setSelectedMcps] = useState([]);
  const [toolsData, setToolsData] = useState(null);
  const [toolsNs, setToolsNs] = useState("");
  const [toolsQ, setToolsQ] = useState("");
  const [selectedTool, setSelectedTool] = useState(null);
  const [toolArgsJson, setToolArgsJson] = useState("{}");
  const [toolRunOut, setToolRunOut] = useState("");
  const toolsReqSeqRef = useRef(0);
  const loadTools = async (announce = false) => {
    const reqId = ++toolsReqSeqRef.current;
    setBusy("tools", true);
    try {
      const [d, m] = await Promise.all([
        api(`/api/tools?ns=${encodeURIComponent(toolsNs)}&q=${encodeURIComponent(toolsQ)}`),
        api("/api/mcps").catch(() => ({ mcps: [] })),
      ]);
      if (reqId !== toolsReqSeqRef.current) return;
      setToolsData(d);
      const list = m.mcps || [];
      setMcps(list);
      setSelectedMcps((prev) => prev.filter((name) => list.some((x) => x.name === name)));
      if (announce) toast(`${(d.tools || []).length} araç, ${list.length} MCP sunucusu bulundu.`);
    } catch (e) {
      if (reqId === toolsReqSeqRef.current) toast(e.message, "err");
    } finally {
      if (reqId === toolsReqSeqRef.current) setBusy("tools", false);
    }
  };

  const runTool = async () => {
    const tName = selectedTool?.name || selectedTool?.ad || "";
    const tNs = selectedTool?.ns || selectedTool?.namespace || "";
    if (!tName) return;
    let parsedArgs = {};
    try {
      parsedArgs = toolArgsJson.trim() ? JSON.parse(toolArgsJson) : {};
    } catch {
      toast("Parametreler geçerli JSON değil.", "err");
      return;
    }
    setBusy("runTool", true);
    setToolRunOut("Çalıştırılıyor…");
    try {
      const res = await api("/api/tools/call", {
        method: "POST",
        body: JSON.stringify({ name: tName, ns: tNs, args: parsedArgs }),
      });
      setToolRunOut(JSON.stringify(res, null, 2));
      toast(`'${tNs ? `${tNs}.` : ""}${tName}' çalıştırıldı.`);
    } catch (e) {
      setToolRunOut(`HATA: ${e.message}`);
      toast(e.message, "err");
    } finally {
      setBusy("runTool", false);
    }
  };
  return {
    loadTools, mcps, setMcps, selectedMcps, setSelectedMcps, toolsData, toolsNs, setToolsNs, toolsQ,
    setToolsQ, selectedTool, setSelectedTool, toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut,
    runTool,
  };
}
