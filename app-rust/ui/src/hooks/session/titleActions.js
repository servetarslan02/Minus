// Sohbeti yıldızlama ve yeniden adlandırma.
import { api } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";

export const toggleStarSession = async (deps, s) => {
  const { loadSessions, toast } = deps;
  try {
    await api(sessionUrl(s.id, "/star"), {
      method: "POST",
      body: JSON.stringify({ starred: !s.starred }),
    });
    loadSessions();
  } catch (e) {
    if (e?.name === "AbortError") return;
    toast(e.message, "err");
  }
};

export const startRenameSession = (deps, s) => {
  const { renameEscRef, setRenamingId, setRenameDraft } = deps;
  if (renameEscRef) renameEscRef.current = false;
  setRenamingId(s.id);
  setRenameDraft(s.title || "");
};

export const cancelRenameSession = ({ setRenamingId, setRenameDraft }) => {
  setRenamingId(null);
  setRenameDraft("");
};

export const commitRenameSession = async (deps, s) => {
  const { renameDraft, setRenamingId, loadSessions, toast } = deps;
  const trimmed = renameDraft.trim();
  setRenamingId(null);
  if (!trimmed || trimmed === (s.title || "")) return;
  try {
    await api(sessionUrl(s.id, "/rename"), {
      method: "POST",
      body: JSON.stringify({ title: trimmed }),
    });
    loadSessions();
    toast("Sohbet yeniden adlandırıldı.");
  } catch (e) {
    if (e?.name === "AbortError") return;
    toast(e.message, "err");
  }
};
