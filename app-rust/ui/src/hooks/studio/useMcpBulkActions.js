import { api } from '../../api.js';

// MCP sunucularını toplu silme ve açıp kapatma.
export function useMcpBulkActions({ selectedMcps, confirmAction, setBusy, toast, setSelectedMcps, loadTools, onRefreshStatus }) {
  const bulkDeleteMcps = async () => {
    if (!selectedMcps.length) return;
    const ok = await confirmAction({
      title: `${selectedMcps.length} MCP sunucusunu sil`,
      description: "Seçili tüm MCP sunucuları kalıcı olarak kaldırılacak.",
      confirmText: "Hepsini sil",
      tone: "danger",
      icon: "mcp",
    });
    if (!ok) return;
    setBusy("bulkMcp", true);
    try {
      const results = await Promise.allSettled(
        selectedMcps.map((name) => api(`/api/mcps/${encodeURIComponent(name)}`, { method: "DELETE" }))
      );
      const okCount = results.filter((r) => r.status === "fulfilled").length;
      const failCount = results.length - okCount;
      if (failCount === 0) {
        toast(`${okCount} MCP silindi.`);
      } else {
        toast(`${okCount} MCP silindi, ${failCount} tanesi silinemedi.`, "err");
      }
      setSelectedMcps([]);
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("bulkMcp", false);
    }
  };

  const toggleMcpEnabled = async (mcp) => {
    const name = String(mcp?.name || "").trim();
    if (!name) return;
    const currentlyEnabled = mcp?.enabled !== false && mcp?.enable !== false;
    const nextEnabled = !currentlyEnabled;
    const argsPayload = Array.isArray(mcp?.args)
      ? mcp.args.map((a) => String(a ?? ""))
      : String(mcp?.args || "");
    setBusy(`toggleMcp:${name}`, true);
    try {
      await api("/api/mcps", {
        method: "POST",
        body: JSON.stringify({
          name,
          command: String(mcp?.command || ""),
          args: argsPayload,
          url: String(mcp?.url || ""),
          enable: nextEnabled,
        }),
      });
      toast(`MCP '${name}' ${nextEnabled ? "açıldı" : "kapatıldı"}.`);
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy(`toggleMcp:${name}`, false);
    }
  };
  return { toggleMcpEnabled, bulkDeleteMcps };
}
