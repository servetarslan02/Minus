// Mesaj kutusu: yazdıkça komut ve dosya listelerini açar, yapıştırılan görseli ekler.
import { composerKeyDown } from "./composerKeys.js";

function onTyped(val, { historyNavRef, setInput, setSlashOpen, setSlashIdx, setAtOpen, setAtQuery }) {
  historyNavRef.current = { cursor: -1, draft: "" };
  setInput(val);
  const isSlash = val.startsWith("/") && !val.includes(" ");
  setSlashOpen(isSlash);
  if (isSlash) {
    setSlashIdx(0);
    setAtOpen(false);
    return;
  }
  const atMatch = /(?:^|\s)@([^\s@]*)$/.exec(val);
  setAtOpen(Boolean(atMatch));
  if (atMatch) setAtQuery(atMatch[1] || "");
}

function onPasted(e, attachImageFile) {
  const items = Array.from(e.clipboardData?.items || []);
  const file = items.find((it) => it.type && it.type.startsWith("image/"))?.getAsFile();
  if (!file) return;
  e.preventDefault();
  attachImageFile(file);
}

export function ComposerInput({ keys, attachImageFile }) {
  return (
    <textarea
      ref={keys.inputRef}
      rows={1}
      value={keys.input}
      onChange={(e) => onTyped(e.target.value, keys)}
      onPaste={(e) => onPasted(e, attachImageFile)}
      onKeyDown={(e) => composerKeyDown(e, keys)}
      aria-label="Mesaj"
      placeholder="İstediğinizi sorun, dosya için @, işlemler için /"
      className="w-full min-w-0 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] placeholder:truncate outline-none resize-none leading-relaxed min-h-[44px] max-h-[220px] px-4 pt-3.5 pb-2"
    />
  );
}
