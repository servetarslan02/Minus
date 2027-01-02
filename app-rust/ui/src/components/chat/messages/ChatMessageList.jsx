import React, { useMemo, useState } from "react";
import { ChevronRight, GitBranch } from "lucide-react";
import UserMessageBubble from "./UserMessageBubble.jsx";
import AssistantMessageBubble from "./AssistantMessageBubble.jsx";
import { ChatSession, ChatTurn } from "../../media/files.js";
import { branchParts } from "../../../utils/chat/chatHelpers.js";

/** İşlerin kendisi değişmedikçe aynı Map; her yoklamada bütün mesajlar yeniden çizilmesin. */
function useJobsById(jobs) {
  const key = JSON.stringify((jobs || []).map((j) => [j.job_id, j.status, j.status === "running" ? 0 : j.elapsed_ms]));
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => new Map((jobs || []).map((j) => [j.job_id, j])), [key]);
}

/** Dalın başı: kaynağın eski kısmı katlı durur, altında dalın kendi konuşması başlar. */
function BranchLine({ count, open, onToggle, children }) {
  return (
    <div className="branch-line">
      <span aria-hidden="true" />
      {count > 0 ? (
        <button type="button" aria-expanded={open} onClick={onToggle}>
          <ChevronRight className={`w-3.5 h-3.5 transition-transform ${open ? "rotate-90" : ""}`} aria-hidden="true" />
          {children}
        </button>
      ) : children}
      <span aria-hidden="true" />
    </div>
  );
}

export default function ChatMessageList({ ctx }) {
  const {
    messages, sessionId, activeSession, slots, liveMetrics, streaming, theme, toast, editingIdx, editDraft, setEditDraft, saveEditAndResend,
    cancelEditMessage, startEditMessage, rewindMessage, forkFromMessage, openReviewPanel, openSession, regenerateFromAssistant, setPreviewArtifact,
  } = ctx;
  const jobsById = useJobsById(slots?.bg_jobs);
  const [openedBranch, setOpenedBranch] = useState("");
  const branch = activeSession?.branch;
  const { folded, inherited } = branchParts(messages, branch);
  const unfolded = openedBranch === sessionId;
  const firstUser = messages.findIndex((m) => m.role === "user");
  let turn = 0;
  return (
    <ChatSession.Provider value={sessionId || ""}>
      {folded > 0 && (
        <BranchLine count={folded} open={unfolded} onToggle={() => setOpenedBranch(unfolded ? "" : sessionId)}>
          {unfolded ? "Önceki mesajları gizle" : `Önceki ${folded} mesaj`}
        </BranchLine>
      )}
      {messages.map((m, idx) => {
        if (m.role === "user") turn += 1;
        if (idx < folded && !unfolded) return null;
        return (
          <React.Fragment key={m.id || `${m.role}-${m.ts || m.created_at || idx}`}>
            <div data-chat-turn={idx} className={m.live ? "chat-turn" : "chat-turn is-settled"}>
              {m.role === "user" ? (
                <UserMessageBubble
                  m={m} idx={idx} editing={editingIdx === idx} editDraft={editingIdx === idx ? editDraft : ""} streaming={streaming} setEditDraft={setEditDraft}
                  saveEditAndResend={saveEditAndResend} cancelEditMessage={cancelEditMessage} startEditMessage={startEditMessage} rewindMessage={rewindMessage}
                />
              ) : (
                <ChatTurn.Provider value={turn}>
                  <AssistantMessageBubble
                    m={m} idx={idx} canRepeat={firstUser >= 0 && firstUser < idx} liveMetrics={m.live ? liveMetrics : null} jobsById={jobsById} streaming={streaming} theme={theme}
                    forkFromMessage={forkFromMessage} openReviewPanel={openReviewPanel} regenerateFromAssistant={regenerateFromAssistant} setPreviewArtifact={setPreviewArtifact} toast={toast}
                  />
                </ChatTurn.Provider>
              )}
            </div>
            {inherited > 0 && idx === inherited - 1 && (
              <BranchLine>
                <button type="button" title="Kaynak sohbeti aç" onClick={() => openSession(branch.of)}>
                  <GitBranch className="w-3.5 h-3.5" aria-hidden="true" />
                  <span className="truncate">{branch.title ? `“${branch.title}” sohbetinden ayrıldı` : "Buradan ayrıldı"}</span>
                </button>
              </BranchLine>
            )}
          </React.Fragment>
        );
      })}
    </ChatSession.Provider>
  );
}
