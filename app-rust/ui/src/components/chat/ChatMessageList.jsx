import React from "react";
import UserMessageBubble from "./UserMessageBubble.jsx";
import AssistantMessageBubble from "./AssistantMessageBubble.jsx";

export default function ChatMessageList({ ctx }) {
  const { messages } = ctx;
  return (
    <>
      {messages.map((m, idx) => (
        <div
          key={m.id || `${m.role}-${m.ts || m.created_at || idx}`}
          data-chat-turn={idx}
          className="scroll-mt-6 transition-shadow duration-300"
        >
          {m.role === "user" ? (
            <UserMessageBubble m={m} idx={idx} ctx={ctx} />
          ) : (
            <AssistantMessageBubble m={m} idx={idx} ctx={ctx} />
          )}
        </div>
      ))}
    </>
  );
}
