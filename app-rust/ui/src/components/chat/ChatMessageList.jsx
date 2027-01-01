import React from "react";
import UserMessageBubble from "./UserMessageBubble.jsx";
import AssistantMessageBubble from "./AssistantMessageBubble.jsx";
import { ChatSession, ChatTurn } from "../media/files.js";

export default function ChatMessageList({ ctx }) {
  const { messages, sessionId } = ctx;
  let turn = 0;
  return (
    <ChatSession.Provider value={sessionId || ""}>
      {messages.map((m, idx) => {
        if (m.role === "user") turn += 1;
        return (
        <div
          key={m.id || `${m.role}-${m.ts || m.created_at || idx}`}
          data-chat-turn={idx}
          className="scroll-mt-6 transition-shadow duration-300"
        >
          {m.role === "user" ? (
            <UserMessageBubble m={m} idx={idx} ctx={ctx} />
          ) : (
            <ChatTurn.Provider value={turn}><AssistantMessageBubble m={m} idx={idx} ctx={ctx} /></ChatTurn.Provider>
          )}
        </div>
        );
      })}
    </ChatSession.Provider>
  );
}
