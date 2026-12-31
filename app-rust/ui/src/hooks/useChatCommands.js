import { api } from "../api.js";

export function useChatCommands({
  sessionId, activeSessionRef, compacting, setCompacting,
  setTheme, setSessionCtxById,
  newChat, openSession, openStudio, loadSessions, exportChatMarkdown,
  toast,
  activeModel, effort, messages, setEffort, streaming,
}) {
  const runCompactSession = async () => {
    if (compacting) return;
    if (streaming) {
      toast("Model yanıt üretirken bağlam sıkıştırılamaz.", "err");
      return;
    }
    if (!sessionId || !messages || messages.length < 2) {
      toast("Sıkıştırılacak yeterli sohbet geçmişi yok.", "info");
      return;
    }
    setCompacting(true);
    toast("Bağlam sıkıştırılıyor…", "info");
    const targetSid = sessionId;
    try {
      const payload = { keep_recent: 6, max_chars: 6000 };
      if (activeModel && typeof activeModel === "string" && activeModel.trim() && !activeModel.includes("yükleniyor")) {
        payload.model = activeModel.trim();
      }
      const res = await api(`/api/sessions/${encodeURIComponent(targetSid)}/compact`, {
        method: "POST",
        body: JSON.stringify(payload),
      });
      if (res?.ok && res.compacted) {
        const nextCtx = Number(res.new_context_len || res.summary_tokens || 0);
        if (nextCtx > 0) {
          setSessionCtxById?.((prev) => ({ ...prev, [targetSid]: nextCtx }));
        }
        toast(
          `Sıkıştırıldı: ${res.removed_items} öğe → ~${res.summary_tokens || 0} token (${res.source}).`,
          "ok"
        );
        if (!activeSessionRef || activeSessionRef.current === targetSid) {
          await openSession(targetSid);
        }
        loadSessions?.();
      } else if (res?.ok && res.reason) {
        toast(res.reason, "info");
      } else {
        toast(res?.error || "Bağlam sıkıştırılamadı.", "err");
      }
      return res;
    } catch (e) {
      toast(`Sıkıştırma hatası: ${e.message}`, "err");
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
    if (k === "agent") { openStudio("agent"); return true; }
    if (k === "tools") { openStudio("tools"); return true; }
    if (k === "skills") { openStudio("skills"); return true; }
    if (k === "memory") { openStudio("memory"); return true; }
    if (k === "notes") { openStudio("notes"); return true; }
    if (k === "system") { openStudio("system"); return true; }
    if (k === "v4") { openStudio("v4hub"); return true; }
    if (k === "export") {
      if (messages.length > 0) exportChatMarkdown();
      else toast("Dışa aktarılacak mesaj yok.", "info");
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
        toast(`Geçersiz efor seviyesi: "${arg}". Geçerli değerler: ${order.join(", ")}`, "err");
        return true;
      }
      const next = arg ? arg : order[(order.indexOf(effort) + 1) % order.length];
      setEffort(next);
      toast(`Düşünme eforu: ${next}`, "ok");
      return true;
    }
    return false;
  };

  return { runCompactSession, runBuiltinSlashCommand };
}
