import { useRef, useState } from 'react';
import { api } from '../../api.js';

// Günlükler ve komut çalıştırma.
export function useSystemPage({ setBusy, toast }) {
  const logReqRef = useRef(0);
  // NOTES & TODOS
  const [psCmd, setPsCmd] = useState("");
  const [psOut, setPsOut] = useState("");
  const [logs, setLogs] = useState([]);
  const [logName, setLogName] = useState("");
  const [logQ, setLogQ] = useState("");
  const [logContent, setLogContent] = useState("");
  const loadLogs = async (announce = false) => {
    setBusy("logs", true);
    try {
      const d = await api("/api/logs");
      setLogs(d.logs || []);
      if (announce) toast(`${(d.logs || []).length} kayıt dosyası bulundu.`);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("logs", false);
    }
  };

  const openLog = async (name) => {
    const reqId = ++logReqRef.current;
    setLogName(name);
    setBusy("openLog", true);
    try {
      const d = await api(
        `/api/logs/${encodeURIComponent(name)}?lines=250&q=${encodeURIComponent(logQ)}`
      );
      if (logReqRef.current !== reqId) return;
      setLogContent(d.content || "(boş)");
    } catch (e) {
      if (logReqRef.current === reqId) setLogContent(`HATA: ${e.message}`);
    } finally {
      if (logReqRef.current === reqId) setBusy("openLog", false);
    }
  };

  const runPs = async () => {
    if (!psCmd.trim()) return;
    setBusy("ps", true);
    setPsOut("Çalıştırılıyor…");
    try {
      const r = await api("/api/shell", { method: "POST", timeoutMs: 0, body: JSON.stringify({ command: psCmd }) });
      setPsOut(
        `[exit ${r.returncode ?? "?"} · ${r.duration_ms ?? 0} ms]\n${r.stdout || ""}${
          r.stderr ? "\n" + r.stderr : ""
        }`
      );
    } catch (e) {
      setPsOut(`HATA: ${e.message}`);
    } finally {
      setBusy("ps", false);
    }
  };
  return {
    psCmd, setPsCmd, psOut, setPsOut, logs, logName, logQ, setLogQ, logContent, loadLogs, openLog, runPs,
  };
}
