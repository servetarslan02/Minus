import { extractPlainText, localDateStr, sessionTitle } from "./chatHelpers.js";

/** Açık sohbeti Markdown dosyası olarak indirir. */
export const exportChatMarkdown = ({ messages, sessions, sessionId, toast }) => {
  if (!messages.length) return;
  const activeSess = sessions.find((s) => s.id === sessionId);
  const title = activeSess ? sessionTitle(activeSess) : "Minus sohbeti";
  const lines = [`# ${title}`, ""];
  for (const m of messages) {
    if (m.role === "user") {
      lines.push("## Kullanıcı", "", String(m.content || ""), "");
    } else {
      const body = extractPlainText(m);
      lines.push("## Minus", "", body || "(Boş yanıt)", "");
    }
  }
  const blob = new Blob([lines.join("\n")], { type: "text/markdown;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  const stamp = localDateStr();
  a.href = url;
  a.download = `minus-sohbet-${stamp}.md`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  toast("Sohbet dosyaya kaydedildi.");
};
