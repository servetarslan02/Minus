import React, { useEffect, useRef } from "react";
import { Braces, FileText, Pencil, X } from "lucide-react";
import { PanelButton } from "../SidePanel.jsx";
import { Button } from "../ui.jsx";

export default function ComposerPopups({ ctx }) {
  const {
    atFiles, atIdx, atOpen, cancelQueuedPrompt, compacting, filteredCommands,
    inputRef, modelLoading, pickWorkspaceFile, queuedItems, runBuiltinSlashCommand,
    setAtIdx, setInput, setSlashIdx, setSlashOpen, slashIdx,
    slashOpen, slashPopRef, steerMessage,
  } = ctx;

  const atPopRef = useRef(null);
  const atHoverRef = useRef(false);

  useEffect(() => {
    if (!atOpen) return;
    if (atHoverRef.current) {
      atHoverRef.current = false;
      return;
    }
    const container = atPopRef.current;
    if (!container || atFiles.length === 0) return;
    const clampedIdx = Math.min(Math.max(0, atIdx), atFiles.length - 1);
    if (clampedIdx === 0) {
      container.scrollTop = 0;
      return;
    }
    const el = container.querySelector(`[data-at-idx="${clampedIdx}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [atOpen, atIdx, atFiles.length]);

  const slashAt = Math.min(slashIdx, filteredCommands.length - 1);
  const atAt = Math.min(Math.max(0, atIdx), atFiles.length - 1);
  return (
    <>
      {slashOpen && filteredCommands.length > 0 && (
        <div ref={slashPopRef} key="slash-menu" role="listbox" aria-label="Komutlar" className="pop pop-dock">
          <div className="pop-hint"><span>Komutlar</span><span><kbd>↑↓</kbd> seç <kbd>Enter</kbd> çalıştır</span></div>
          {filteredCommands.map((cmd, ci) => (
            <button
              key={cmd.key}
              data-slash-idx={ci}
              data-at={ci === slashAt || undefined}
              type="button"
              role="option"
              aria-selected={ci === slashAt}
              className="pop-item"
              onMouseEnter={() => setSlashIdx(ci)}
              onClick={() => {
                setSlashOpen(false);
                setSlashIdx(0);
                if (cmd.kind === "action") {
                  setInput("");
                  runBuiltinSlashCommand(cmd.key);
                } else {
                  setInput(`/${cmd.key} `);
                  inputRef.current?.focus();
                }
              }}
            >
              <code>/{cmd.key}</code>
              <span className="min-w-0 flex-1 truncate text-[var(--text-secondary)]">{cmd.desc}</span>
              {cmd.badge && <span className="ui-badge">{cmd.badge}</span>}
            </button>
          ))}
        </div>
      )}

      {atOpen && (
        <div ref={atPopRef} key="at-file-menu" role="listbox" aria-label="Dosyalar" className="pop pop-dock">
          <div className="pop-hint"><span>Dosya ya da koddan ad</span><span><kbd>↑↓</kbd> seç <kbd>Enter</kbd> ekle <kbd>Esc</kbd> kapat</span></div>
          {atFiles.length === 0 && <p className="pop-empty">Eşleşen dosya yok</p>}
          {atFiles.map((f, i) => (
            <button
              key={f.isSymbol ? `sym:${f.path}:${f.line}:${f.name}` : f.path}
              data-at-idx={i}
              data-at={i === atAt || undefined}
              type="button"
              role="option"
              aria-selected={i === atAt}
              data-testid={f.isSymbol ? "at-symbol-item" : "at-file-item"}
              className="pop-item"
              title={f.rel}
              onMouseEnter={() => {
                atHoverRef.current = true;
                setAtIdx(i);
              }}
              onClick={() => pickWorkspaceFile(f)}
            >
              {f.isSymbol ? <Braces className="w-4 h-4 shrink-0" aria-hidden="true" /> : <FileText className="w-4 h-4 shrink-0" aria-hidden="true" />}
              <span className="pop-text">
                {f.isSymbol ? f.name : f.rel.split(/[\\/]/).pop()}
                <small>{f.isSymbol ? `${f.rel}, satır ${f.line}` : f.rel}</small>
              </span>
              <span className="pop-meta">{f.isSymbol ? f.kind : `${Math.max(1, Math.round((f.size || 0) / 1024)).toLocaleString("tr-TR")} KB`}</span>
            </button>
          ))}
        </div>
      )}

      {queuedItems.length > 0 && (
        <section key="queue-strip" aria-label="Sıradaki mesajlar" className="dock-queue">
          <div className="pop-hint">
            <span>Sırada {queuedItems.length} mesaj</span>
            <span>
              {compacting
                ? "Sıkıştırma bitince sırayla gönderilir"
                : modelLoading
                  ? "Model yüklenince sırayla gönderilir"
                  : "Yanıt bitince sırayla gönderilir"}
            </span>
          </div>
          <ol>
            {queuedItems.map((it) => (
              <li key={it.id}>
                <span className="min-w-0 flex-1 truncate" title={it.content}>{it.content}</span>
                {!compacting && !modelLoading && (
                  <Button size="xs" variant="ghost" title="Süren yanıtı durdurur ve bu mesajı hemen gönderir" onClick={() => steerMessage?.(it.content, it.id)}>Hemen gönder</Button>
                )}
                <PanelButton
                  icon={Pencil}
                  label="Düzenle"
                  iconClassName="!w-3.5 !h-3.5"
                  onClick={() => {
                    cancelQueuedPrompt(it.id);
                    setInput((draft) => (draft.trim() ? `${draft.trimEnd()}\n${it.content}` : it.content));
                    setTimeout(() => inputRef.current?.focus(), 20);
                  }}
                />
                <PanelButton icon={X} label="Sıradan çıkar" danger iconClassName="!w-3.5 !h-3.5" onClick={() => cancelQueuedPrompt(it.id)} />
              </li>
            ))}
          </ol>
        </section>
      )}
    </>
  );
}
