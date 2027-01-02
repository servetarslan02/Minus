import { ChevronDown, ChevronRight } from "lucide-react";
import ModelBrandIcon from "../../common/ModelBrandIcon.jsx";
import { ModelList } from "./ModelList.jsx";

// Mesaj kutusundaki model seçici.
export default function ComposerModelPicker({ activateModel, activeModel, loadModels, modelName, modelPopOpen, modelPopRef, modelsData, openStudio, setModelPopOpen, setPlusMenuOpen, setSvcPopOpen }) {
  return (
    <div ref={modelPopRef} className="@2xl:relative min-w-0">
      <button
        type="button"
        data-testid="composer-model-btn"
        onClick={() => {
          setModelPopOpen((v) => !v);
          setSvcPopOpen?.(false);
          setPlusMenuOpen(false);
          loadModels?.();
        }}
        className="inline-flex items-center gap-1.5 h-7 px-2 rounded-lg text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer min-w-0 max-w-full"
        title={modelName || "Model seç"}
        aria-expanded={Boolean(modelPopOpen)}
      >
        <ModelBrandIcon name={modelName} size={15} />
        <span className="truncate max-w-[210px]">{modelName || "Model seç"}</span>
        <ChevronDown className="w-3.5 h-3.5 opacity-65 shrink-0" />
      </button>

      {modelPopOpen && (
        <div
          data-testid="composer-model-popover"
          className="glass-panel absolute bottom-full mb-2 left-0 w-[348px] max-w-full @2xl:max-w-none max-h-[420px] overflow-y-auto rounded-[14px] p-1.5 z-50"
        >
          <ModelList
            models={modelsData?.models || []}
            activeModel={activeModel}
            onPick={(m) => {
              setModelPopOpen(false);
              activateModel?.(m);
            }}
          />
          <div className="border-t border-[var(--border)] mt-1.5 pt-1.5">
            <button
              type="button"
              onClick={() => {
                setModelPopOpen(false);
                openStudio?.("models");
              }}
              className="w-full px-2.5 py-2 rounded-lg text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] flex items-center justify-between cursor-pointer transition"
            >
              <span>Model ayarları</span>
              <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)]" />
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
