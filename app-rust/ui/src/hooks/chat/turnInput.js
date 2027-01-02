// Gönderilecek mesajın parçaları: yazı, ekler, komut açılımı ve ekranda görünen hâli.
import { BUILTIN_SLASH_COMMANDS } from "../../utils/app/appConstants.js";

// Kutudan gelmeyen mesaj (kuyruk, yeniden üretme, düzenleme) kendi ekleriyle gider: kullanıcının kutuda hazırladığı yazı
// ve ekler ne gönderilir ne silinir. `attachments: { docs, image }` mesajın ekleri, `fromComposer` kutudan geldiğidir.
export function readSubmission(deps, overrideText, reattachOpts) {
  const isSteer = Boolean(reattachOpts?.steer);
  const fromComposer = overrideText === undefined || Boolean(reattachOpts?.fromComposer);
  const own = reattachOpts?.attachments || (fromComposer ? null : {});
  const isReattach = Boolean(reattachOpts && !isSteer && !reattachOpts.attachments && !reattachOpts.fromComposer);
  const docsSnap = own ? own.docs || [] : isReattach ? [] : deps.attachedDocs;
  const img = own ? own.image || "" : isReattach ? "" : deps.attachUrl;
  const text = isReattach
    ? String(reattachOpts.userText || "")
    : (overrideText !== undefined ? overrideText : deps.input).trim();
  return { isSteer, fromComposer, own, isReattach, docsSnap, img, text };
}

function splitCommand(text) {
  const cmd = text.split(/\s+/)[0].slice(1).toLowerCase();
  return { cmd, rest: text.slice(cmd.length + 1).trim() };
}

/** Uygulamanın kendi komutuysa çalıştırır; mesaj modele gitmez. */
export function ranBuiltinCommand(deps, { isReattach, text }) {
  if (isReattach || !text.startsWith("/")) return false;
  const { cmd, rest } = splitCommand(text);
  if (!deps.runBuiltinSlashCommand(cmd, rest)) return false;
  deps.setInput("");
  deps.setSlashOpen(false);
  return true;
}

/** Modele giden metin: komutun açılımı ve ekli belgeler yazının önüne eklenir. */
export function buildPrompt(deps, { isReattach, text, docsSnap }) {
  const cmds = deps.status?.active?.commands || {};
  let prompt = text;
  if (!isReattach && text.startsWith("/")) {
    const { cmd, rest } = splitCommand(text);
    const promptCmd = BUILTIN_SLASH_COMMANDS.find((c) => c.key === cmd && c.kind === "prompt");
    if (promptCmd?.prompt) {
      prompt = `${promptCmd.prompt}${rest ? "\n\n" + rest : ""}`;
    } else if (cmds[cmd]) {
      prompt = `${cmds[cmd]}${rest ? "\n\n" + rest : ""}`;
    }
  }
  if (docsSnap.length > 0) {
    const prefix = docsSnap.map((d) => `[Ekli Belge: ${d.filename}]\n${d.text}`).join("\n\n");
    prompt = `${prefix}\n\n${prompt || "Bu dosyaları incele ve özetle."}`;
  }
  return prompt;
}

/** Kullanıcı balonu ve altında akacak boş yanıtı ekrana koyar; kutudan gidenin kutusunu boşaltır. */
export function showTurn(deps, submission, baseMessages, startTs) {
  const { isReattach, own, docsSnap, img, text } = submission;
  const live = { role: "assistant", blocks: [], live: true, meta: { startTs } };
  if (isReattach) {
    deps.setMessages([...(Array.isArray(baseMessages) ? baseMessages : deps.messages), live]);
    return;
  }
  const displayUser =
    docsSnap.length > 0
      ? `${text || "Ekli dosyaları incele."}\n\n${docsSnap.map((d) => `📎 ${d.filename} (${d.chars} krk)`).join(" · ")}`
      : text || "[Görsel]";
  // `sent`: ekranda görünen etiket değil, gerçekten gönderilen parçalar.
  const appended = [{ role: "user", content: displayUser, image: img, sent: { text, docs: docsSnap, image: img } }, live];
  if (Array.isArray(baseMessages)) deps.setMessages([...baseMessages, ...appended]);
  else deps.setMessages((prev) => [...prev, ...appended]);
  if (!own) {
    deps.setInput("");
    deps.setAttachUrl("");
    deps.setAttachedDocs([]);
    deps.setAtOpen(false);
    deps.setSlashOpen(false);
  }
}
