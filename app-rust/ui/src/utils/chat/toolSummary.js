// Art arda gelen araç adımlarını tek satırda özetler.
import { TOOL } from "./toolNames.js";

const READ_TOOL_NAMES = new Set([TOOL.READ_FILE, TOOL.LIST_DIRECTORY]);

const SEARCH_TOOL_NAMES = new Set([TOOL.SEARCH_FILES, TOOL.FIND_FILES, TOOL.RAG_SEARCH, TOOL.MEMORY_SEARCH, TOOL.WEB_SEARCH, TOOL.FIND_TOOL]);

const EDIT_TOOL_NAMES = new Set([TOOL.EDIT_FILE, TOOL.WRITE_FILE]);

const SHELL_TOOL_NAMES = new Set([TOOL.POWERSHELL, "shell", TOOL.RUN_BACKGROUND_JOB, TOOL.VIEW_BACKGROUND_JOB, TOOL.LIST_BACKGROUND_JOBS, TOOL.STOP_BACKGROUND_JOB]);

export function summarizeToolGroup(items) {
  let readCnt = 0;
  let searchCnt = 0;
  let editCnt = 0;
  let shellCnt = 0;
  let otherCnt = 0;
  let totalDurMs = 0;
  let errCount = 0;
  let runningBlock = null;
  let total = 0;
  for (const it of items || []) {
    const b = it?.block || it;
    if (!b || (b.type && b.type !== "tool")) continue;
    total += 1;
    const name = String(b.name || "");
    if (READ_TOOL_NAMES.has(name)) readCnt += 1;
    else if (SEARCH_TOOL_NAMES.has(name)) searchCnt += 1;
    else if (EDIT_TOOL_NAMES.has(name)) editCnt += 1;
    else if (SHELL_TOOL_NAMES.has(name)) shellCnt += 1;
    else otherCnt += 1;
    if (b.isError) errCount += 1;
    if (!b.done) runningBlock = b;
    const d = b.durationMs > 0 ? b.durationMs : b.endedAt && b.startedAt ? Math.max(0, b.endedAt - b.startedAt) : 0;
    totalDurMs += d;
  }
  const parts = [];
  if (readCnt > 0) parts.push(`${readCnt} okuma`);
  if (searchCnt > 0) parts.push(`${searchCnt} arama`);
  if (editCnt > 0) parts.push(`${editCnt} düzenleme`);
  if (shellCnt > 0) parts.push(`${shellCnt} komut`);
  if (otherCnt > 0) parts.push(`${otherCnt} diğer`);
  return {
    total,
    breakdown: parts.join(", "),
    totalDurMs,
    errCount,
    runningBlock,
  };
}
