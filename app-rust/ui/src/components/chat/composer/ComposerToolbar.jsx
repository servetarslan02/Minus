import { Plus, MicOff, Mic } from 'lucide-react';
import ComposerPlusMenu from './ComposerPlusMenu.jsx';
import ComposerModelPicker from './ComposerModelPicker.jsx';
import CharacterPicker from './CharacterPicker.jsx';
import { EffortToggle } from '../messages/ChatWidgets.jsx';
import ContextRing from './ContextRing.jsx';
import { AnimatePresence } from 'framer-motion';
import { SendControls } from './SendControls.jsx';

// Kutunun alt çubuğu: artı menüsü, model, bağlam halkası ve gönderme.
export function ComposerToolbar({
  plusMenuRef, setPlusMenuOpen, plusMenuOpen, addYoutubeLink, fileRef, inputRef, setInput, attachAnyFile,
  activateModel, activeModel, loadModels, modelName, modelPopOpen, modelPopRef, modelsData, openStudio,
  setModelPopOpen, setSvcPopOpen, character, characterBusy, messages, pickCharacter, toast, effort,
  setEffort, streaming, qwen4, sessionId, slots, currentSessionCtx, activeCtx, ctx, liveMetrics,
  runCompactSession, compacting, toggleMic, listening, input, attachUrl, attachedDocs, stopStream,
  queueMode, recordSentPrompt, sendMessage, enqueuePrompt, modelLoading,
}) {
  return (
    <div className="flex items-center justify-between gap-2 px-3 pb-2.5 pt-1">
      <div className="flex items-center gap-1.5 min-w-0 flex-1">
        <div ref={plusMenuRef} className="relative">
          <button
            type="button"
            data-testid="composer-plus-btn"
            onClick={() => setPlusMenuOpen((v) => !v)}
            className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer shrink-0 transition ${
              plusMenuOpen
                ? "bg-[var(--bg-active)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
            }`}
            title="Dosya ya da kaynak ekle"
            aria-label="Dosya ya da kaynak ekle"
            aria-expanded={plusMenuOpen}
          >
            <Plus className="w-4 h-4" />
          </button>
          <ComposerPlusMenu {...{ addYoutube: addYoutubeLink, fileRef, inputRef, plusMenuOpen, setInput, setPlusMenuOpen }} />
        </div>
        <input
          ref={fileRef}
          type="file"
          multiple
          accept="image/*,.pdf,.docx,.xlsx,.xlsm,.xlsb,.xls,.pptx,.pptm,.ppsx,.txt,.md,.rs,.js,.jsx,.ts,.tsx,.py,.cs,.json,.yaml,.yml,.toml,.csv,.html,.css,.sql"
          hidden
          onChange={(e) => {
            const files = Array.from(e.target.files || []);
            e.target.value = "";
            for (const f of files) attachAnyFile(f);
          }}
        />
        {/* Model Seçici (Mesaj Kutusunun İçinde — Antigravity Stili + Marka İkonları) */}
        <ComposerModelPicker {...{ activateModel, activeModel, loadModels, modelName, modelPopOpen, modelPopRef, modelsData, openStudio, setModelPopOpen, setPlusMenuOpen, setSvcPopOpen }} />
        <CharacterPicker character={character} busy={characterBusy} started={messages.length > 0} onPick={pickCharacter} onManage={() => openStudio?.("characters")} toast={toast} />
      </div>

      <div className="flex items-center gap-1.5 shrink-0">
        <EffortToggle
          value={effort}
          onChange={setEffort}
          streaming={streaming}
          qwen4={qwen4}
        />
        <ContextRing
          sessionId={sessionId}
          streaming={streaming}
          slots={slots}
          sessionCtx={currentSessionCtx}
          maxCtx={activeCtx}
          cloudActive={Boolean(ctx?.status?.active?.cloud_provider)}
          messages={messages}
          cachedTokens={liveMetrics.cached || 0}
          onCompact={runCompactSession}
          compacting={compacting}
          canCompact={Boolean(sessionId && messages.length >= 2)}
        />
        <button
          type="button"
          onClick={toggleMic}
          className={`w-7 h-7 rounded-lg flex items-center justify-center cursor-pointer shrink-0 transition ${
            listening
              ? "bg-[var(--accent-soft)] text-[var(--accent-text)] animate-pulse"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
          }`}
          title={
            listening
              ? "Dinlemeyi durdur"
              : "Konuşarak yaz"
          }
          aria-label={listening ? "Dinlemeyi durdur" : "Konuşarak yaz"}
          aria-pressed={Boolean(listening)}
        >
          {listening ? <MicOff className="w-3.5 h-3.5" /> : <Mic className="w-3.5 h-3.5" />}
        </button>
        <AnimatePresence mode="wait" initial={false}>
          <SendControls
            {...{
              streaming, input, attachUrl, attachedDocs, stopStream, queueMode,
              recordSentPrompt, sendMessage, enqueuePrompt, compacting, modelLoading,
            }}
          />
        </AnimatePresence>
      </div>
    </div>
  );
}
