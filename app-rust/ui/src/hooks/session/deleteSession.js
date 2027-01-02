// Sohbet silme.
import { api } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";
import { sessionTitle } from "../../utils/chat/chatHelpers.js";

export const deleteSession = async (deps, id, deleteFiles = false) => {
  const { setSessionCtxById, activeSessionRef, sessionId, startNewChat, loadSessions, toast } = deps;
  try {
    const qs = deleteFiles ? "?delete_files=1" : "";
    const res = await api(sessionUrl(id, `${qs}`), { method: "DELETE" });
    setSessionCtxById((prev) => {
      const next = { ...prev };
      delete next[id];
      return next;
    });
    if (activeSessionRef.current === id || sessionId === id) startNewChat();
    loadSessions();
    if (res?.delete_files_error) {
      toast(`Sohbet silindi ama klasör silinemedi: ${res.delete_files_error}`, "err");
    } else {
      toast(
        deleteFiles && res?.deleted_files
          ? "Sohbet ve çalışma klasöründeki dosyalar silindi."
          : "Sohbet silindi.",
        "ok"
      );
    }
  } catch (e) {
    toast(e.message || "Sohbet silinemedi.", "err");
  }
};

/** Silmeden önce sorar; çalışma klasöründe dosya varsa onları da sorar. */
export const requestDeleteSession = async (deps, s) => {
  const { askConfirm } = deps;
  let sandbox = null;
  let unknown = false;
  try {
    sandbox = await api(sessionUrl(s.id, "/sandbox"));
  } catch {
    unknown = true;
  }
  const fileCount = Number(sandbox?.file_count || 0);
  if (fileCount > 0) {
    const kb = Math.max(1, Math.round(Number(sandbox?.total_bytes || 0) / 1024));
    const choice = await askConfirm({
      title: "Sohbeti ve Dosyaları Sil",
      description: `"${sessionTitle(s)}" sohbetine ait çalışma klasöründe ${fileCount} dosya (${kb} KB) bulunuyor. Dosyalar da silinsin mi?`,
      confirmText: "Sohbet + Dosyaları Sil",
      secondaryText: "Dosyalar Kalsın",
      cancelText: "Vazgeç",
      tone: "danger",
      icon: "trash",
    });
    if (choice === true) {
      deleteSession(deps, s.id, true);
    } else if (choice === "secondary") {
      deleteSession(deps, s.id, false);
    }
    return;
  }
  const ok = await askConfirm({
    title: "Sohbeti Sil",
    description: `"${sessionTitle(s)}" sohbeti ve içindeki mesajlar kalıcı olarak silinecek.${unknown ? " Çalışma klasörüne bakılamadı; içinde dosya varsa diskte kalır." : ""}`,
    confirmText: "Sohbeti Sil",
    cancelText: "Vazgeç",
    tone: "danger",
    icon: "trash",
  });
  if (ok) deleteSession(deps, s.id, false);
};
