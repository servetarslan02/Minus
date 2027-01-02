import { useRef } from "react";
import { newChat } from "./newChat.js";
import { openSession } from "./openSession.js";
import { deleteSession, requestDeleteSession } from "./deleteSession.js";
import { cancelRenameSession, commitRenameSession, startRenameSession, toggleStarSession } from "./titleActions.js";
import { exportChatMarkdown } from "../../utils/chat/exportMarkdown.js";

/** Sohbet açma, silme, adlandırma ve dışa aktarma; `props` uygulamanın durum ve başvuruları. */
export function useSessionCrud(props) {
  const sessionAbortRef = useRef(null);
  const openSeqRef = useRef(0);
  const deps = { ...props, sessionAbortRef, openSeqRef };
  deps.startNewChat = () => newChat(deps);
  return {
    newChat: deps.startNewChat,
    openSession: (id) => openSession(deps, id),
    deleteSession: (id, deleteFiles) => deleteSession(deps, id, deleteFiles),
    requestDeleteSession: (s) => requestDeleteSession(deps, s),
    toggleStarSession: (s) => toggleStarSession(deps, s),
    startRenameSession: (s) => startRenameSession(deps, s),
    cancelRenameSession: () => cancelRenameSession(deps),
    commitRenameSession: (s) => commitRenameSession(deps, s),
    exportChatMarkdown: () => exportChatMarkdown(deps),
  };
}
