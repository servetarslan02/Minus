import { useMemo } from 'react';
import { BUILTIN_SLASH_COMMANDS } from '../../utils/app/appConstants.js';

// Etkin motor adı, eğik çizgi süzgeci ve selamlama.
export function useComposerHints({ status, strataUp, llamaUp, modelsData, activeModel, input }) {
  const activeEngineLabel = status?.active?.cloud_provider
    ? (status.active.cloud_name || status.active.cloud_provider)
    : (strataUp ? "Strata" : llamaUp ? "GGUF" : "");
  const activeMissing = (modelsData?.models || []).some(
    (m) => m.in_ini === activeModel && m.missing_on_disk
  );
  const slashQuery = input.startsWith("/") ? input.slice(1).split(/\s+/)[0].toLowerCase() : "";
  const filteredCommands = useMemo(
    () =>
      BUILTIN_SLASH_COMMANDS.filter(
        (c) =>
          !slashQuery ||
          String(c.key || "").toLowerCase().includes(slashQuery) ||
          String(c.desc || "").toLowerCase().includes(slashQuery)
      ),
    [slashQuery]
  );
  const hourNow = new Date().getHours();
  const greeting =
    hourNow < 6
      ? "İyi geceler"
      : hourNow < 12
        ? "Günaydın"
        : hourNow < 18
          ? "İyi günler"
          : "İyi akşamlar";
  return { activeEngineLabel, activeMissing, filteredCommands, greeting };
}
