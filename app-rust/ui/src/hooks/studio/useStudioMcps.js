import { useState } from 'react';
import { api } from '../../api.js';
import { useMcpBulkActions } from './useMcpBulkActions.js';

// Stüdyonun MCP sayfası.
export function useStudioMcps({ toast, setBusy, loadTools, onRefreshStatus, askConfirm, mcps, setMcps, selectedMcps, setSelectedMcps }) {
  const [mcpForm, setMcpForm] = useState({
    name: "",
    command: "npx",
    args: "",
    url: "",
    enable: true,
  });

  const saveMcp = async () => {
    const name = mcpForm.name.trim();
    if (!name) return toast("MCP adı gerekli.", "err");
    const isHttp = Boolean((mcpForm.url || "").trim());
    const payload = isHttp
      ? { name, command: "", args: "", url: mcpForm.url.trim(), enable: mcpForm.enable ?? true }
      : { name, command: (mcpForm.command || "").trim(), args: (mcpForm.args || "").trim(), url: "", enable: mcpForm.enable ?? true };
    setBusy("saveMcp", true);
    try {
      await api("/api/mcps", {
        method: "POST",
        body: JSON.stringify(payload),
      });
      toast(`MCP '${name}' eklendi.`);
      setMcpForm({ name: "", command: isHttp ? "" : "npx", args: "", url: "", enable: true });
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveMcp", false);
    }
  };

  const confirmAction = async (opts) => {
    if (typeof askConfirm === "function") return askConfirm(opts);
    return false;
  };

  const deleteMcp = async (name) => {
    const ok = await confirmAction({
      title: "MCP sunucusunu sil",
      description: `"${name}" sunucusu Minus'tan kaldırılacak.`,
      confirmText: "Sil",
      tone: "danger",
      icon: "mcp",
    });
    if (!ok) return;
    try {
      await api(`/api/mcps/${encodeURIComponent(name)}`, { method: "DELETE" });
      toast(`MCP '${name}' silindi.`);
      setSelectedMcps((prev) => prev.filter((x) => x !== name));
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const { toggleMcpEnabled, bulkDeleteMcps } = useMcpBulkActions({ selectedMcps, confirmAction, setBusy, toast, setSelectedMcps, loadTools, onRefreshStatus });
  return {
    mcpForm, setMcpForm, saveMcp, toggleMcpEnabled, confirmAction, deleteMcp, bulkDeleteMcps,
  };
}
