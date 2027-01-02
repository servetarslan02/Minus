import React, { useEffect, useRef } from "react";
import { AnimatePresence } from 'framer-motion';
import { QueueStrip } from '../popups/QueueStrip.jsx';
import { AtFileMenu } from '../popups/AtFileMenu.jsx';
import { SlashMenu } from '../popups/SlashMenu.jsx';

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

  return (
    <>
            <AnimatePresence>
              {slashOpen && filteredCommands.length > 0 && (
                <SlashMenu
                  key="slash-menu"
                  slashPopRef={slashPopRef}
                  filteredCommands={filteredCommands}
                  slashIdx={slashIdx}
                  setSlashIdx={setSlashIdx}
                  setSlashOpen={setSlashOpen}
                  setInput={setInput}
                  runBuiltinSlashCommand={runBuiltinSlashCommand}
                  inputRef={inputRef}
                />
              )}
            </AnimatePresence>

            <AnimatePresence>
              {atOpen && (
                <AtFileMenu
                  key="at-file-menu"
                  atPopRef={atPopRef}
                  atFiles={atFiles}
                  atIdx={atIdx}
                  atHoverRef={atHoverRef}
                  setAtIdx={setAtIdx}
                  pickWorkspaceFile={pickWorkspaceFile}
                />
              )}
              {queuedItems.length > 0 && (
                <QueueStrip
                  key="queue-strip"
                  queuedItems={queuedItems}
                  compacting={compacting}
                  modelLoading={modelLoading}
                  steerMessage={steerMessage}
                  cancelQueuedPrompt={cancelQueuedPrompt}
                  setInput={setInput}
                  inputRef={inputRef}
                />
              )}
            </AnimatePresence>

    </>
  );
}
