import { sessionUrl } from "../../utils/app/sessionUrl.js";
import { api } from "../../api.js";
import { effortOf } from "../../utils/engine/effort.js";

export function useChatCommands({
  sessionId, activeSessionRef, compacting, setCompacting,
  setTheme, setSessionCtxById,
  newChat, openSession, openStudio, loadSessions, exportChatMarkdown,
  toast,
  effort, messages, setEffort, streaming,
}) {
  const runCompactSession = async () => {
    if (compacting) return;
    if (streaming) {
      toast("Model yanıt yazarken sohbet özetlenemez.", "err");
      return;
    }
    if (!sessionId || !messages || messages.length < 2) {
      toast("Özetlenecek kadar mesaj yok.", "info");
      return;
    }
    setCompacting(true);
    toast("Context özetleniyor…", "info");
    const targetSid = sessionId;
    try {
      const res = await api(sessionUrl(targetSid, "/compact"), { method: "POST", timeoutMs: 0 });
      if (res?.ok && res.compacted) {
        const nextCtx = Number(res.new_context_len || 0);
        if (nextCtx > 0) {
          setSessionCtxById?.((prev) => ({ ...prev, [targetSid]: nextCtx }));
        }
        toast(
          res.source === "llm"
            ? `${res.removed_items} eski mesaj özetlendi. Sohbet geçmişin yerinde duruyor.`
            : `${res.removed_items} eski mesaj model yanıt vermediği için kısa listeyle özetlendi.`,
          "ok"
        );
        if (!activeSessionRef || activeSessionRef.current === targetSid) {
          await openSession(targetSid);
        }
        loadSessions?.();
      } else if (res?.ok && res.reason) {
        toast(res.reason, "info");
      } else {
        toast(res?.error || "Context özetlenemedi.", "err");
      }
      return res;
    } catch (e) {
      toast(`Sohbet özetlenemedi: ${e.message}`, "err");
      return { ok: false, compacted: false, error: e.message };
    } finally {
      setCompacting(false);
    }
  };

  const runBuiltinSlashCommand = (cmdKey, rest = "") => {
    const k = String(cmdKey || "").toLowerCase();
    if (k === "compact") { runCompactSession(); return true; }
    if (k === "new" || k === "clear") { newChat(); return true; }
    if (k === "studio" || k === "models") { openStudio("models"); return true; }
    if (k === "agent") { openStudio("rules"); return true; }
    if (k === "tools") { openStudio("tools"); return true; }
    if (k === "skills") { openStudio("skills"); return true; }
    if (k === "memory") { openStudio("memory"); return true; }
    if (k === "notes") { openStudio("notes"); return true; }
    if (k === "system") { openStudio("maintenance"); return true; }
    if (k === "v4") { openStudio("gateway"); return true; }
    if (k === "export") {
      if (messages.length > 0) exportChatMarkdown();
      else toast("Kaydedilecek mesaj yok.", "info");
      return true;
    }
    if (k === "theme") {
      setTheme((t) => (t === "dark" ? "light" : "dark"));
      return true;
    }
    if (k === "effort") {
      const order = ["off", "low", "medium", "high", "xhigh", "max"];
      const arg = rest.trim().toLowerCase();
      if (arg && !order.includes(arg)) {
        toast(`"${arg}" diye bir düşünme düzeyi yok. Yazabileceklerin: ${order.join(", ")}`, "err");
        return true;
      }
      // Sunucunun en üst düzeyi xhigh'dır; "max" onu seçer. Sıradaki düzeye geçerken iki kez sayılmaz.
      const levels = order.filter((level) => level !== "max");
      const next = arg === "max" ? "xhigh" : arg || levels[(levels.indexOf(effort) + 1) % levels.length];
      setEffort(next);
      toast(`Düşünme düzeyi: ${effortOf(next).label}`, "ok");
      return true;
    }
    return false;
  };

  return { runCompactSession, runBuiltinSlashCommand };
}
