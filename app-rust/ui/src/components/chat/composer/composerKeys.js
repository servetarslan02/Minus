// Mesaj kutusunun tuşları: dosya listesi, komut listesi, geçmiş ve gönderme.
import { stepInputHistory } from "../../../utils/app/inputHistory.js";

const clamp = (i, n) => Math.min(Math.max(0, i), n - 1);

/** `@` dosya listesi açıkken ok, Enter, Tab ve Esc. İşlediyse `true`. */
function mentionKey(e, { atOpen, atFiles, atIdx, setAtIdx, setAtOpen, pickWorkspaceFile }) {
  if (!atOpen || atFiles.length === 0) return false;
  const n = atFiles.length;
  if (e.key === "ArrowDown") setAtIdx((i) => (clamp(i, n) + 1) % n);
  else if (e.key === "ArrowUp") setAtIdx((i) => (clamp(i, n) - 1 + n) % n);
  else if (e.key === "Enter" || e.key === "Tab") {
    const picked = atFiles[Math.min(atIdx, n - 1)];
    if (picked) pickWorkspaceFile(picked);
  } else if (e.key === "Escape") setAtOpen(false);
  else return false;
  e.preventDefault();
  return true;
}

function pickCommand(e, { filteredCommands, slashIdx, setSlashOpen, setSlashIdx, setInput, runBuiltinSlashCommand }) {
  const picked = filteredCommands[Math.min(slashIdx, filteredCommands.length - 1)];
  if (!picked) return;
  setSlashOpen(false);
  setSlashIdx(0);
  if (e.key === "Enter" && picked.kind === "action") {
    setInput("");
    runBuiltinSlashCommand(picked.key);
  } else {
    setInput(`/${picked.key} `);
  }
}

/** `/` komut listesi açıkken. */
function slashKey(e, deps) {
  const { slashOpen, filteredCommands, slashNavByKeyRef, setSlashIdx, setSlashOpen } = deps;
  if (!slashOpen || filteredCommands.length === 0) return false;
  const n = filteredCommands.length;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    slashNavByKeyRef.current = true;
    const step = e.key === "ArrowDown" ? 1 : -1;
    setSlashIdx((i) => (i + step + n) % n);
  } else if (e.key === "Enter" || e.key === "Tab") pickCommand(e, deps);
  else if (e.key === "Escape") setSlashOpen(false);
  else return false;
  e.preventDefault();
  return true;
}

function showRecalled(e, { historyNavRef, setInput, inputRef }, res) {
  e.preventDefault();
  historyNavRef.current = { cursor: res.cursor, draft: res.draft };
  setInput(res.nextInput);
  requestAnimationFrame(() => {
    if (!inputRef.current) return;
    const pos = res.nextInput.length;
    inputRef.current.setSelectionRange(pos, pos);
  });
}

/** İlk satırda yukarı, son satırda aşağı ok: daha önce gönderilenler arasında gezer. */
function historyKey(e, deps) {
  if ((e.key !== "ArrowUp" && e.key !== "ArrowDown") || e.shiftKey || e.altKey || e.ctrlKey || e.metaKey) return false;
  const { input, historyNavRef, promptHistory } = deps;
  const ta = e.currentTarget;
  const up = e.key === "ArrowUp" && !input.slice(0, ta.selectionStart ?? 0).includes("\n");
  const down = e.key === "ArrowDown" && historyNavRef.current.cursor !== -1 && !input.slice(ta.selectionEnd ?? 0).includes("\n");
  if (!up && !down) return false;
  const { cursor, draft } = historyNavRef.current;
  const res = stepInputHistory({ history: promptHistory, cursor, draft, currentInput: input, direction: up ? "up" : "down" });
  if (!res.changed) return false;
  showRecalled(e, deps, res);
  return true;
}

/** Enter gönderir; model meşgulken mesaj kuyruğa girer. */
function enterKey(e, { input, attachUrl, attachedDocs, recordSentPrompt, queueMode, enqueuePrompt, sendMessage }) {
  if (e.key !== "Enter" || e.shiftKey) return;
  e.preventDefault();
  if (!input.trim() && !attachUrl && attachedDocs.length === 0) return;
  recordSentPrompt(input);
  if (queueMode && !input.trim().startsWith("/")) {
    enqueuePrompt(input);
  } else {
    sendMessage();
  }
}

export function composerKeyDown(e, deps) {
  if (mentionKey(e, deps) || slashKey(e, deps) || historyKey(e, deps)) return;
  enterKey(e, deps);
}
