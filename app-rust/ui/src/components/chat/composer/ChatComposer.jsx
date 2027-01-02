import ComposerAttachments from "./ComposerAttachments.jsx";
import ComposerPopups from "./ComposerPopups.jsx";
import { useRef, useState } from "react";
import { api } from "../../../api.js";
import { traitsOf } from "../../../utils/engine/modelSettings.js";
import { activeTitle, isActiveModel } from "../../../utils/engine/pickModels.js";
import { ComposerInput } from "./ComposerInput.jsx";
import { useAutoGrow, useOutsideClose, usePromptHistory } from "./useComposerBox.js";
import { addYoutube } from "./addYoutube.js";
import { ComposerToolbar } from './ComposerToolbar.jsx';
import { ScrollDownButton } from './ScrollDownButton.jsx';

export default function ChatComposer({ ctx, padClassName = "", corner = null }) {
  const { activateModel, activeCtx, activeModel, atFiles, atIdx, atOpen, attachAnyFile, attachedDocs, attachImageFile, attachUrl, character, characterBusy, compacting, pickCharacter, currentSessionCtx, effort, enqueuePrompt, fileRef, filteredCommands, input, inputRef, listening, liveMetrics, loadModels, messages, modelLoading, modelPopOpen, modelPopRef, modelsData, openStudio, pickWorkspaceFile, runBuiltinSlashCommand, runCompactSession, scrollToBottom, sendMessage, sessionId, setAtIdx, setAtOpen, setAtQuery, setAttachedDocs, setAttachUrl, setEffort, setInput, setModelPopOpen, setSlashIdx, setSlashOpen, setSvcPopOpen, showScrollDown, slashIdx, slashNavByKeyRef, slashOpen, slots, stopStream, streaming, toast, toggleMic } = ctx;
  const queueMode = Boolean(streaming || compacting || modelLoading);
  const [plusMenuOpen, setPlusMenuOpen] = useState(false);
  const plusMenuRef = useRef(null);
  const { historyNavRef, promptHistory, recordSentPrompt } = usePromptHistory(messages);
  useOutsideClose(plusMenuOpen, plusMenuRef, setPlusMenuOpen);
  useAutoGrow(inputRef, input);
  const focusInput = () => setTimeout(() => inputRef.current?.focus(), 30);

  const addYoutubeLink = () => addYoutube({ input, focusInput, toast, setAttachedDocs });

  const modelName = activeTitle(modelsData?.models, activeModel);
  const qwen4 = !ctx?.status?.active?.cloud_provider && traitsOf((modelsData?.models || []).find((m) => isActiveModel(m, activeModel))).qwen4;

  return (
    <>
        <div className={`@container pb-3.5 pt-2 shrink-0 composer-fade relative z-20 transition-[padding] duration-200 ${padClassName}`}>
         <div className="relative">
          {corner}
          <div className="chat-col relative">
            <ScrollDownButton showScrollDown={showScrollDown} messages={messages} scrollToBottom={scrollToBottom} />
            <ComposerPopups ctx={ctx} />
            <div className="composer-dock rounded-[18px] flex flex-col">
              <ComposerAttachments {...{ attachUrl, attachedDocs, setAttachUrl, setAttachedDocs }} />

              <ComposerInput
                attachImageFile={attachImageFile}
                keys={{
                  input, inputRef, setInput, historyNavRef, promptHistory, recordSentPrompt, queueMode, enqueuePrompt,
                  sendMessage, attachUrl, attachedDocs, atOpen, atFiles, atIdx, setAtIdx, setAtOpen, setAtQuery,
                  pickWorkspaceFile, slashOpen, filteredCommands, slashIdx, setSlashIdx, setSlashOpen, slashNavByKeyRef,
                  runBuiltinSlashCommand,
                }}
              />

              <ComposerToolbar
                {...{
                  plusMenuRef, setPlusMenuOpen, plusMenuOpen, addYoutubeLink, fileRef, inputRef,
                  setInput, attachAnyFile, activateModel, activeModel, loadModels, modelName,
                  modelPopOpen, modelPopRef, modelsData, openStudio, setModelPopOpen, setSvcPopOpen,
                  character, characterBusy, messages, pickCharacter, toast, effort, setEffort, streaming,
                  qwen4, sessionId, slots, currentSessionCtx, activeCtx, ctx, liveMetrics,
                  runCompactSession, compacting, toggleMic, listening, input, attachUrl, attachedDocs,
                  stopStream, queueMode, recordSentPrompt, sendMessage, enqueuePrompt, modelLoading,
                }}
              />
            </div>

          </div>
         </div>
        </div>
    </>
  );
}
