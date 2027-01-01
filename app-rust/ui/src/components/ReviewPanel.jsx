import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  Columns2,
  FileCode2,
  FileDiff,
  FolderOpen,
  ListCollapse,
  Loader2,
  Lock,
  Maximize2,
  Minimize2,
  MoreVertical,
  Search,
  Settings,
  Space,
  Undo2,
  X,
} from "lucide-react";
import { Highlight } from "prism-react-renderer";
import { api } from "../api.js";
import { detectPrismLang, getVsCodeChrome } from "../utils/codeTheme.js";
import { foldTr } from "../utils/chatHelpers.js";
import { clampReviewPanelWidth } from "../utils/floatingDockLayout.js";

const REVIEW_WIDTH_KEY = "minus_review_width_v1";

function loadSavedReviewWidth() {
  try {
    const raw = Number(localStorage.getItem(REVIEW_WIDTH_KEY));
    if (Number.isFinite(raw) && raw > 0) {
      return clampReviewPanelWidth(raw, typeof window !== "undefined" ? window.innerWidth : 1440);
    }
  } catch {}
  return clampReviewPanelWidth(540, typeof window !== "undefined" ? window.innerWidth : 1440);
}

/** Dosya uzantısına göre Antigravity tarzı renkli ikon */
function FileTypeIcon({ filename }) {
  const name = String(filename || "").toLowerCase();
  if (name.endsWith(".lock")) {
    return <Lock className="w-3.5 h-3.5 text-[#8b949e] shrink-0" />;
  }
  if (name.endsWith(".toml") || name.endsWith(".yaml") || name.endsWith(".yml") || name.endsWith(".json") || name.endsWith(".ini")) {
    return <Settings className="w-3.5 h-3.5 text-[#8b949e] shrink-0" />;
  }
  if (name.endsWith(".rs")) {
    return (
      <span className="w-4 h-4 rounded-full bg-[#ea580c]/20 text-[#f97316] inline-flex items-center justify-center text-[9.5px] font-bold font-mono shrink-0">
        R
      </span>
    );
  }
  if (name.endsWith(".js") || name.endsWith(".jsx") || name.endsWith(".mjs")) {
    return <FileCode2 className="w-3.5 h-3.5 text-[#eab308] shrink-0" />;
  }
  if (name.endsWith(".ts") || name.endsWith(".tsx")) {
    return <FileCode2 className="w-3.5 h-3.5 text-[#38bdf8] shrink-0" />;
  }
  if (name.endsWith(".py")) {
    return <FileCode2 className="w-3.5 h-3.5 text-[#60a5fa] shrink-0" />;
  }
  if (name.endsWith(".css") || name.endsWith(".scss")) {
    return <FileCode2 className="w-3.5 h-3.5 text-[#a78bfa] shrink-0" />;
  }
  return <FileCode2 className="w-3.5 h-3.5 text-[#8b949e] shrink-0" />;
}

/** Dosya yolunu (isim + klasör yolu) olarak böler */
function splitFilePath(fullPath, fallbackName) {
  const norm = String(fullPath || "").replace(/\\/g, "/");
  const idx = norm.lastIndexOf("/");
  if (idx < 0) return { name: fallbackName || norm, dir: "" };
  const name = fallbackName || norm.slice(idx + 1);
  let dir = norm.slice(0, idx);
  // Kök yolunu kısalt (C:/Users/.../Minus/ -> relative)
  const minusIdx = dir.toLowerCase().indexOf("/minus/");
  if (minusIdx >= 0) {
    dir = dir.slice(minusIdx + 7);
  } else if (dir.toLowerCase().endsWith("/minus")) {
    dir = "";
  }
  return { name, dir };
}

/** Ortak ön-ek / son-ek kırpmalı LCS satır diff */
function computeLineDiff(beforeText, afterText, ignoreWhitespace = false) {
  const a = beforeText ? beforeText.replace(/\r\n/g, "\n").split("\n") : [];
  const b = afterText ? afterText.replace(/\r\n/g, "\n").split("\n") : [];
  const eq = (x, y) => (ignoreWhitespace ? x.trim() === y.trim() : x === y);

  let prefix = 0;
  while (prefix < a.length && prefix < b.length && eq(a[prefix], b[prefix])) {
    prefix++;
  }
  let suffix = 0;
  while (
    suffix < a.length - prefix &&
    suffix < b.length - prefix &&
    eq(a[a.length - 1 - suffix], b[b.length - 1 - suffix])
  ) {
    suffix++;
  }

  const rows = [];
  for (let p = 0; p < prefix; p++) {
    rows.push({ type: "ctx", oldLine: p + 1, newLine: p + 1, text: b[p] });
  }

  const midA = a.slice(prefix, a.length - suffix);
  const midB = b.slice(prefix, b.length - suffix);
  const n = midA.length;
  const m = midB.length;

  if (n * m > 250000) {
    for (let i = 0; i < n; i++) {
      rows.push({ type: "del", oldLine: prefix + i + 1, newLine: null, text: midA[i] });
    }
    for (let j = 0; j < m; j++) {
      rows.push({ type: "add", oldLine: null, newLine: prefix + j + 1, text: midB[j] });
    }
  } else {
    const dp = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        if (eq(midA[i], midB[j])) dp[i][j] = dp[i + 1][j + 1] + 1;
        else dp[i][j] = dp[i + 1][j] >= dp[i][j + 1] ? dp[i + 1][j] : dp[i][j + 1];
      }
    }
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (eq(midA[i], midB[j])) {
        rows.push({ type: "ctx", oldLine: prefix + i + 1, newLine: prefix + j + 1, text: midB[j] });
        i++;
        j++;
      } else if (dp[i + 1][j] >= dp[i][j + 1]) {
        rows.push({ type: "del", oldLine: prefix + i + 1, newLine: null, text: midA[i] });
        i++;
      } else {
        rows.push({ type: "add", oldLine: null, newLine: prefix + j + 1, text: midB[j] });
        j++;
      }
    }
    while (i < n) {
      rows.push({ type: "del", oldLine: prefix + i + 1, newLine: null, text: midA[i] });
      i++;
    }
    while (j < m) {
      rows.push({ type: "add", oldLine: null, newLine: prefix + j + 1, text: midB[j] });
      j++;
    }
  }

  const sufOldStart = a.length - suffix;
  const sufNewStart = b.length - suffix;
  for (let s = 0; s < suffix; s++) {
    rows.push({
      type: "ctx",
      oldLine: sufOldStart + s + 1,
      newLine: sufNewStart + s + 1,
      text: b[sufNewStart + s],
    });
  }
  return rows;
}

/** Tool diff (unified diff string) fallback ayrıştırıcı */
function parseUnifiedToolDiff(toolDiff) {
  if (!toolDiff) return [];
  const lines = String(toolDiff).replace(/\r\n/g, "\n").split("\n");
  const rows = [];
  let oldN = 1;
  let newN = 1;
  for (const ln of lines) {
    if (
      ln.startsWith("+++") ||
      ln.startsWith("---") ||
      ln.startsWith("diff --git ") ||
      ln.startsWith("index ")
    ) {
      continue;
    }
    const hunk = ln.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
    if (hunk) {
      oldN = Number(hunk[1]) || 1;
      newN = Number(hunk[2]) || 1;
      continue;
    }
    if (ln.startsWith("+")) {
      rows.push({ type: "add", oldLine: null, newLine: newN++, text: ln.slice(1) });
    } else if (ln.startsWith("-")) {
      rows.push({ type: "del", oldLine: oldN++, newLine: null, text: ln.slice(1) });
    } else {
      rows.push({
        type: "ctx",
        oldLine: oldN++,
        newLine: newN++,
        text: ln.startsWith(" ") ? ln.slice(1) : ln,
      });
    }
  }
  return rows;
}

/** Uzun değişmemiş satır bloklarını "+N satır daha" şeklinde katlar */
function buildCollapsedSegments(rows, contextRadius = 3, expandedRanges = {}) {
  const total = rows.length;
  if (total === 0) return [];
  const visible = new Uint8Array(total);
  let hasChanges = false;

  for (let i = 0; i < total; i++) {
    if (rows[i].type !== "ctx") {
      hasChanges = true;
      const s = Math.max(0, i - contextRadius);
      const e = Math.min(total - 1, i + contextRadius);
      for (let k = s; k <= e; k++) visible[k] = 1;
    }
  }
  // Dosyanın ilk 3 satırını da Antigravity gibi göster
  for (let k = 0; k < Math.min(3, total); k++) visible[k] = 1;

  if (!hasChanges) {
    for (let k = 0; k < Math.min(40, total); k++) visible[k] = 1;
  }

  // Kullanıcının genişlettiği aralıkları aç
  for (const [key, val] of Object.entries(expandedRanges)) {
    const [startStr, endStr] = key.split(":");
    const s = Number(startStr);
    const e = Number(endStr);
    if (!Number.isFinite(s) || !Number.isFinite(e)) continue;
    if (val === "all") {
      for (let k = s; k <= e && k < total; k++) visible[k] = 1;
    } else if (val && typeof val === "object") {
      const topExtra = Number(val.top) || 0;
      const botExtra = Number(val.bottom) || 0;
      for (let k = s; k < Math.min(e + 1, s + topExtra); k++) visible[k] = 1;
      for (let k = Math.max(s, e - botExtra + 1); k <= e; k++) visible[k] = 1;
    }
  }

  const segments = [];
  let i = 0;
  while (i < total) {
    if (visible[i]) {
      const start = i;
      while (i < total && visible[i]) i++;
      segments.push({ kind: "rows", start, end: i - 1 });
    } else {
      const start = i;
      while (i < total && !visible[i]) i++;
      segments.push({ kind: "fold", start, end: i - 1, count: i - start });
    }
  }
  return segments;
}

const InlineDiffBody = React.memo(function InlineDiffBody({
  file,
  diffData,
  loading,
  error,
  splitView,
  ignoreWhitespace,
  theme,
}) {
  const [expandedFolds, setExpandedFolds] = useState({});
  const vs = useMemo(() => getVsCodeChrome(theme), [theme]);
  const isLight = vs.isLight;
  const language = useMemo(() => detectPrismLang(file?.path || file?.name || ""), [file]);

  const { rows, missingSnapshot } = useMemo(() => {
    if (file?.createdInSession && diffData && !diffData.has_snapshot && typeof diffData.after === "string") {
      const lines = diffData.after.replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n");
      return {
        rows: lines.map((text, i) => ({ type: "add", oldLine: null, newLine: i + 1, text })),
        missingSnapshot: false,
      };
    }
    if (diffData?.has_snapshot && (typeof diffData.before === "string" || typeof diffData.after === "string")) {
      return {
        rows: computeLineDiff(diffData.before || "", diffData.after || "", ignoreWhitespace),
        missingSnapshot: false,
      };
    }
    if (file?.toolDiff) {
      return {
        rows: parseUnifiedToolDiff(file.toolDiff),
        missingSnapshot: false,
      };
    }
    if (diffData && typeof diffData.after === "string" && diffData.after.length > 0) {
      const lines = diffData.after.replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n");
      return {
        rows: lines.map((text, i) => ({ type: "ctx", oldLine: i + 1, newLine: i + 1, text })),
        missingSnapshot: true,
      };
    }
    return { rows: [], missingSnapshot: false };
  }, [diffData, file?.toolDiff, file?.createdInSession, ignoreWhitespace]);

  const allCode = useMemo(() => rows.map((r) => r.text).join("\n"), [rows]);
  const segments = useMemo(
    () => buildCollapsedSegments(rows, 3, expandedFolds),
    [rows, expandedFolds]
  );

  const expandFold = (seg, mode) => {
    const key = `${seg.start}:${seg.end}`;
    setExpandedFolds((prev) => {
      if (mode === "all") return { ...prev, [key]: "all" };
      const cur = prev[key] && typeof prev[key] === "object" ? prev[key] : { top: 0, bottom: 0 };
      const next =
        mode === "top"
          ? { ...cur, top: cur.top + 10 }
          : { ...cur, bottom: cur.bottom + 10 };
      if (next.top + next.bottom >= seg.count) {
        return { ...prev, [key]: "all" };
      }
      return { ...prev, [key]: next };
    });
  };

  if (loading) {
    return (
      <div className="px-4 py-5 flex items-center gap-2 text-[12px] text-[#8b949e]">
        <Loader2 className="w-3.5 h-3.5 animate-spin" />
        <span>Fark yükleniyor…</span>
      </div>
    );
  }

  if (error && rows.length === 0) {
    return (
      <div className="px-4 py-4 text-[12px] text-[#f85149] bg-[#f85149]/5">
        {error}
      </div>
    );
  }

  if (rows.length === 0) {
    return (
      <div className="px-4 py-4 text-[12px] text-[#8b949e]">
        Gösterilecek satır farkı bulunamadı.
      </div>
    );
  }

  const codeBg = isLight ? "bg-[#ffffff]" : "bg-[#0d0e12]";
  const foldBg = isLight
    ? "bg-[#f3f4f6] border-y border-black/[0.06]"
    : "bg-[#14161b] border-y border-white/[0.06]";
  const pillCls = isLight
    ? "bg-white hover:bg-gray-100 border border-black/[0.10] text-[#4b5563]"
    : "bg-[#1c1f26] hover:bg-[#252932] border border-white/[0.09] text-[#9aa0ac]";

  return (
    <div className={`font-mono text-[12px] leading-[1.6] overflow-x-auto ${codeBg}`}>
      {missingSnapshot && (
        <div
          className={`sticky left-0 px-3 py-1.5 text-[11px] font-sans border-b ${
            isLight
              ? "bg-[#f6f8fa] border-black/[0.06] text-[#57606a]"
              : "bg-[#14161b] border-white/[0.06] text-[#8b949e]"
          }`}
        >
          Önceki anlık görüntü bulunamadı; güncel dosya içeriği gösteriliyor.
        </div>
      )}
      <Highlight theme={vs.prismTheme} code={allCode} language={language}>
        {({ tokens, getTokenProps }) => (
          <div className={splitView ? "w-full" : "min-w-full w-max"}>
            {segments.map((seg, si) => {
              if (seg.kind === "fold") {
                return (
                  <div
                    key={`fold-${si}`}
                    className={`sticky left-0 flex items-center justify-center gap-2 px-3 py-1 select-none ${foldBg}`}
                  >
                    <button
                      type="button"
                      onClick={() => expandFold(seg, "all")}
                      className={`px-3 py-0.5 rounded-md text-[11.5px] font-sans transition cursor-pointer ${pillCls}`}
                    >
                      +{seg.count.toLocaleString("tr-TR")} satır daha
                    </button>
                    {seg.count > 10 && (
                      <div className="inline-flex flex-col gap-0.5">
                        <button
                          type="button"
                          onClick={() => expandFold(seg, "top")}
                          title="Üstten 10 satır aç"
                          className={`px-1.5 py-0 rounded text-[10px] leading-[15px] transition cursor-pointer ${pillCls}`}
                        >
                          +10
                        </button>
                        <button
                          type="button"
                          onClick={() => expandFold(seg, "bottom")}
                          title="Alttan 10 satır aç"
                          className={`px-1.5 py-0 rounded text-[10px] leading-[15px] transition cursor-pointer ${pillCls}`}
                        >
                          +10
                        </button>
                      </div>
                    )}
                  </div>
                );
              }

              const slice = rows.slice(seg.start, seg.end + 1);
              if (splitView) {
                return (
                  <div key={`rows-${si}`} className="py-0.5">
                    {slice.map((r, offset) => {
                      const idx = seg.start + offset;
                      const lineTokens = tokens[idx] || [];
                      const isAdd = r.type === "add";
                      const isDel = r.type === "del";
                      return (
                        <div key={idx} className="grid grid-cols-2 min-w-[520px]">
                          {/* Sol (Eski) */}
                          <div
                            className={`flex px-2 border-r ${
                              isLight ? "border-black/[0.06]" : "border-white/[0.06]"
                            } ${
                              isDel
                                ? isLight
                                  ? "bg-[#ffebe9] border-l-[3px] border-l-[#cf222e]"
                                  : "bg-[#45151a]/85 border-l-[3px] border-l-[#f85149]"
                                : isAdd
                                  ? isLight
                                    ? "bg-[#f6f8fa] opacity-40"
                                    : "bg-white/[0.015] opacity-35"
                                  : "border-l-[3px] border-l-transparent"
                            }`}
                          >
                            <span className="w-9 pr-2 text-right select-none text-[#6e7681] shrink-0 tabular">
                              {isAdd ? "" : r.oldLine ?? ""}
                            </span>
                            <span className="whitespace-pre truncate">
                              {!isAdd &&
                                (lineTokens.length > 0
                                  ? lineTokens.map((tok, ti) => (
                                      <span key={ti} {...getTokenProps({ token: tok })} />
                                    ))
                                  : r.text || " ")}
                            </span>
                          </div>
                          {/* Sağ (Yeni) */}
                          <div
                            className={`flex px-2 ${
                              isAdd
                                ? isLight
                                  ? "bg-[#e6ffec] border-l-[3px] border-l-[#1a7f37]"
                                  : "bg-[#123822]/85 border-l-[3px] border-l-[#2ea043]"
                                : isDel
                                  ? isLight
                                    ? "bg-[#f6f8fa] opacity-40"
                                    : "bg-white/[0.015] opacity-35"
                                  : "border-l-[3px] border-l-transparent"
                            }`}
                          >
                            <span className="w-9 pr-2 text-right select-none text-[#6e7681] shrink-0 tabular">
                              {isDel ? "" : r.newLine ?? ""}
                            </span>
                            <span className="whitespace-pre truncate">
                              {!isDel &&
                                (lineTokens.length > 0
                                  ? lineTokens.map((tok, ti) => (
                                      <span key={ti} {...getTokenProps({ token: tok })} />
                                    ))
                                  : r.text || " ")}
                            </span>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                );
              }

              return (
                <div key={`rows-${si}`} className="py-0.5">
                  {slice.map((r, offset) => {
                    const idx = seg.start + offset;
                    const lineTokens = tokens[idx] || [];
                    const rowCls =
                      r.type === "add"
                        ? isLight
                          ? "bg-[#e6ffec] border-l-[3px] border-l-[#1a7f37]"
                          : "bg-[#123822]/85 border-l-[3px] border-l-[#2ea043]"
                        : r.type === "del"
                          ? isLight
                            ? "bg-[#ffebe9] border-l-[3px] border-l-[#cf222e]"
                            : "bg-[#45151a]/85 border-l-[3px] border-l-[#f85149]"
                          : `border-l-[3px] border-l-transparent ${isLight ? "hover:bg-black/[0.03]" : "hover:bg-white/[0.025]"}`;
                    const lineNum = r.type === "del" ? r.oldLine : r.newLine ?? r.oldLine;
                    const signChar = r.type === "add" ? "+" : r.type === "del" ? "-" : " ";
                    const signCls =
                      r.type === "add"
                        ? isLight
                          ? "text-[#1a7f37]"
                          : "text-[#3fb950]"
                        : r.type === "del"
                          ? isLight
                            ? "text-[#cf222e]"
                            : "text-[#f85149]"
                          : "text-transparent";
                    return (
                      <div key={idx} className={`flex min-w-full pl-2 pr-4 ${rowCls}`}>
                        <span className="w-10 pr-2 text-right select-none text-[#6e7681] shrink-0 tabular">
                          {lineNum ?? ""}
                        </span>
                        <span className={`w-4 shrink-0 text-center select-none font-semibold ${signCls}`}>
                          {signChar}
                        </span>
                        <span className="whitespace-pre">
                          {lineTokens.length > 0
                            ? lineTokens.map((tok, ti) => (
                                <span key={ti} {...getTokenProps({ token: tok })} />
                              ))
                            : r.text || " "}
                        </span>
                      </div>
                    );
                  })}
                </div>
              );
            })}
          </div>
        )}
      </Highlight>
    </div>
  );
});

export default function ReviewPanel({

  files = [],
  allSessionFiles = [],
  initialExpandedPath = null,
  revertedPaths = new Set(),
  onMarkReverted,
  onAcceptAll,
  totalMutations = 0,
  signature = "",
  width,
  onWidthWanted,
  streaming = false,
  theme = "dark",
  onClose,
  toast,
}) {
  const isLight = theme === "light";
  const [drawerWidth, setDrawerWidth] = useState(() => loadSavedReviewWidth());
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    onWidthWanted(maximized ? Math.round(window.innerWidth * 0.72) : drawerWidth);
  }, [drawerWidth, maximized, onWidthWanted]);
  const [resizing, setResizing] = useState(false);
  const resizeRef = useRef(null);
  const resizeCleanupRef = useRef(null);
  useEffect(() => () => {
    resizeCleanupRef.current?.();
    resizeCleanupRef.current = null;
  }, []);

  const [filterMode, setFilterMode] = useState(() =>
    files.length === 0 && allSessionFiles.length > 0 ? "all" : "unprocessed"
  ); // unprocessed | all | reverted
  const [filterPopOpen, setFilterPopOpen] = useState(false);
  const [actionPopOpen, setActionPopOpen] = useState(false);
  const [morePopOpen, setMorePopOpen] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [splitView, setSplitView] = useState(false);
  const [ignoreWhitespace, setIgnoreWhitespace] = useState(false);
  const [undoingAll, setUndoingAll] = useState(false);

  const [expandedMap, setExpandedMap] = useState(() => {
    if (initialExpandedPath) return { [initialExpandedPath]: true };
    return {};
  });
  const [diffCache, setDiffCache] = useState({}); // path -> { loading, data, error }

  const filterRef = useRef(null);
  const actionRef = useRef(null);
  const moreRef = useRef(null);

  // Dış tıklamalarda popoverları kapat
  useEffect(() => {
    const onDown = (e) => {
      if (filterPopOpen && filterRef.current && !filterRef.current.contains(e.target)) {
        setFilterPopOpen(false);
      }
      if (actionPopOpen && actionRef.current && !actionRef.current.contains(e.target)) {
        setActionPopOpen(false);
      }
      if (morePopOpen && moreRef.current && !moreRef.current.contains(e.target)) {
        setMorePopOpen(false);
      }
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [filterPopOpen, actionPopOpen, morePopOpen]);

  const displayedFiles = useMemo(() => {
    const source = filterMode === "all" ? allSessionFiles : files;
    let list = source;
    if (filterMode === "unprocessed") {
      list = source.filter((f) => !revertedPaths.has(f.path));
    } else if (filterMode === "reverted") {
      list = allSessionFiles.filter((f) => revertedPaths.has(f.path));
    }
    const q = foldTr(searchQuery.trim());
    if (q) {
      list = list.filter(
        (f) =>
          foldTr(f.name).includes(q) ||
          foldTr(f.path).includes(q)
      );
    }
    return list;
  }, [filterMode, files, allSessionFiles, revertedPaths, searchQuery]);

  const totalAdded = useMemo(
    () => displayedFiles.reduce((s, f) => s + (Number(f.added) || 0), 0),
    [displayedFiles]
  );
  const totalRemoved = useMemo(
    () => displayedFiles.reduce((s, f) => s + (Number(f.removed) || 0), 0),
    [displayedFiles]
  );

  const loadFileDiff = useCallback(async (filePath) => {
    if (!filePath) return;
    setDiffCache((prev) => {
      if (prev[filePath]?.loading || prev[filePath]?.data) return prev;
      return { ...prev, [filePath]: { loading: true, data: null, error: "" } };
    });
    try {
      const res = await api(`/api/file-history/diff?path=${encodeURIComponent(filePath)}`);
      setDiffCache((prev) => ({
        ...prev,
        [filePath]: res?.ok
          ? { loading: false, data: res, error: "" }
          : { loading: false, data: null, error: res?.error || "Dosya farkı yüklenemedi." },
      }));
    } catch (e) {
      setDiffCache((prev) => ({
        ...prev,
        [filePath]: { loading: false, data: null, error: e.message || "Bağlantı hatası." },
      }));
    }
  }, []);

  // Başlangıçta seçili dosya varsa farkını yükle
  useEffect(() => {
    if (initialExpandedPath) {
      setExpandedMap((prev) => ({ ...prev, [initialExpandedPath]: true }));
      loadFileDiff(initialExpandedPath);
    }
  }, [initialExpandedPath, loadFileDiff]);

  const toggleFile = (filePath) => {
    setExpandedMap((prev) => {
      const next = !prev[filePath];
      if (next) loadFileDiff(filePath);
      return { ...prev, [filePath]: next };
    });
  };

  const allExpanded =
    displayedFiles.length > 0 && displayedFiles.every((f) => Boolean(expandedMap[f.path]));

  const toggleExpandAll = () => {
    if (allExpanded) {
      setExpandedMap({});
    } else {
      const next = {};
      for (const f of displayedFiles) {
        next[f.path] = true;
        loadFileDiff(f.path);
      }
      setExpandedMap(next);
    }
  };

  const handleRevertAll = async () => {
    const active = displayedFiles.filter((f) => !revertedPaths.has(f.path));
    if (undoingAll || active.length === 0) return;
    setUndoingAll(true);
    try {
      const res = await api("/api/undo/revert-files", {
        method: "POST",
        body: JSON.stringify({ paths: active.map((f) => f.path) }),
      });
      if (res?.ok) {
        onMarkReverted?.(res.reverted || []);
        toast?.(`Geri alındı: ${(res.reverted || []).length} dosya eski haline döndürüldü.`);
      } else {
        toast?.(res?.error || "Geri alınacak kayıt bulunamadı.", "err");
      }
    } catch (e) {
      toast?.(`Geri alma hatası: ${e.message}`, "err");
    } finally {
      setUndoingAll(false);
      setActionPopOpen(false);
    }
  };

  const handleRevertOne = async (e, filePath) => {
    e.stopPropagation();
    try {
      const res = await api("/api/undo/revert-files", {
        method: "POST",
        body: JSON.stringify({ paths: [filePath] }),
      });
      if (res?.ok) {
        onMarkReverted?.(res.reverted || [filePath]);
        toast?.("Dosya eski haline geri alındı.");
      } else {
        toast?.(res?.error || "Geri alınamadı.", "err");
      }
    } catch (err) {
      toast?.(`Geri alma hatası: ${err.message}`, "err");
    }
  };

  const startResize = (e) => {
    if (e.button !== 0 || maximized) return;
    e.preventDefault();
    resizeCleanupRef.current?.();
    resizeRef.current = { startX: e.clientX, startWidth: width };
    setResizing(true);
    const onMove = (ev) => {
      const r = resizeRef.current;
      if (!r) return;
      if (ev.buttons === 0) {
        onUp(ev);
        return;
      }
      const next = clampReviewPanelWidth(r.startWidth + (r.startX - ev.clientX), window.innerWidth);
      setDrawerWidth(next);
    };
    const onCancel = () => {
      cleanup();
      resizeRef.current = null;
      setResizing(false);
    };
    const cleanup = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onCancel);
      resizeCleanupRef.current = null;
    };
    const onUp = (ev) => {
      cleanup();
      const r = resizeRef.current;
      resizeRef.current = null;
      setResizing(false);
      if (r) {
        const finalW = clampReviewPanelWidth(r.startWidth + (r.startX - ev.clientX), window.innerWidth);
        setDrawerWidth(finalW);
        try {
          localStorage.setItem(REVIEW_WIDTH_KEY, String(finalW));
        } catch {}
      }
    };
    resizeCleanupRef.current = cleanup;
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("blur", onCancel);
  };

  const panelBg = isLight
    ? "bg-[#f8f8f6] border-l border-black/[0.10] text-[#18181b]"
    : "bg-[#111216] border-l border-white/[0.08] text-[#e6e8ee]";
  const borderCls = isLight ? "border-black/[0.08]" : "border-white/[0.07]";
  const popoverCls = isLight
    ? "bg-white border border-black/[0.11] shadow-xl text-[#18181b]"
    : "bg-[#1c1e24] border border-white/[0.11] shadow-[0_16px_44px_rgba(0,0,0,0.72)] text-[#e6e8ee]";
  const rowHoverCls = isLight ? "hover:bg-black/[0.045]" : "hover:bg-white/[0.05]";

  const filterLabel =
    filterMode === "unprocessed"
      ? "İşlenmemiş"
      : filterMode === "all"
        ? "Tümü"
        : "Geri Alınanlar";

  return (
    <section
      data-testid="review-panel"
      aria-label="İnceleme Paneli"
      style={{
        width: `${width}px`,
      }}
      className={`h-screen shrink-0 flex flex-col relative z-30 select-none ${panelBg}`}
    >
      {/* Sol Yeniden Boyutlandırma Tutamacı */}
      {!maximized && (
        <div
          onPointerDown={startResize}
          title="Genişliği ayarlamak için sürükle"
          className={`absolute top-0 bottom-0 -left-1 w-2 cursor-col-resize z-40 transition ${
            resizing ? "bg-[#3b82f6]/50" : "hover:bg-[#3b82f6]/30"
          }`}
        />
      )}

      {/* 1. Üst Sekme Çubuğu (Antigravity Tab Bar) */}
      <div
        className={`h-[46px] px-3 flex items-center justify-between gap-2 border-b shrink-0 ${borderCls}`}
      >
        <div className="flex items-center gap-1.5 min-w-0">
          <div
            className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-[9px] text-[13px] font-medium border ${
              isLight
                ? "bg-black/[0.06] border-black/[0.08] text-[#18181b]"
                : "bg-[#22242a] border-white/[0.07] text-[#f0f2f6]"
            }`}
          >
            <FileDiff className="w-3.5 h-3.5 opacity-90" />
            <span>İnceleme</span>
          </div>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            onClick={() => setMaximized((v) => !v)}
            title={maximized ? "Normal genişlik" : "Genişlet"}
            className={`w-7 h-7 rounded-lg inline-flex items-center justify-center text-[#8e939e] hover:text-current transition cursor-pointer ${rowHoverCls}`}
          >
            {maximized ? <Minimize2 className="w-3.5 h-3.5" /> : <Maximize2 className="w-3.5 h-3.5" />}
          </button>
          <button
            type="button"
            data-testid="review-close-btn"
            onClick={onClose}
            title="İncelemeyi kapat (Genel Bakış'a dön)"
            className={`w-7 h-7 rounded-lg inline-flex items-center justify-center text-[#8e939e] hover:text-current transition cursor-pointer ${rowHoverCls}`}
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* 2. Araç Çubuğu (İşlenmemiş v | +N -M | [İşle v] ⋮ 🔍 ≡) */}
      <div
        className={`h-[48px] px-3 flex items-center justify-between gap-2 border-b shrink-0 ${borderCls}`}
      >
        <div className="flex items-center gap-2.5 min-w-0">
          {/* Filtre Dropdown */}
          <div ref={filterRef} className="relative">
            <button
              type="button"
              onClick={() => setFilterPopOpen((v) => !v)}
              className={`h-[30px] px-2.5 rounded-lg border text-[12.5px] font-medium inline-flex items-center gap-1.5 transition cursor-pointer ${
                isLight
                  ? "bg-white border-black/[0.11] text-[#18181b] hover:bg-black/[0.03]"
                  : "bg-[#1a1c21] border-white/[0.09] text-[#dcdfe6] hover:bg-[#22242a]"
              }`}
            >
              <span>{filterLabel}</span>
              <ChevronDown className="w-3.5 h-3.5 opacity-70" />
            </button>
            {filterPopOpen && (
              <div className={`absolute left-0 top-9 w-[164px] rounded-xl py-1 z-50 ${popoverCls}`}>
                {[
                  { id: "unprocessed", label: "İşlenmemiş" },
                  { id: "all", label: "Tümü" },
                  { id: "reverted", label: "Geri Alınanlar" },
                ].map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => {
                      setFilterMode(opt.id);
                      setFilterPopOpen(false);
                    }}
                    className={`w-full px-3 py-1.5 text-left text-[12.5px] flex items-center justify-between cursor-pointer transition ${rowHoverCls}`}
                  >
                    <span>{opt.label}</span>
                    {filterMode === opt.id && <Check className="w-3.5 h-3.5 text-[#3b82f6]" />}
                  </button>
                ))}
              </div>
            )}
          </div>

          {/* Toplam +N -M */}
          <div className="inline-flex items-center gap-1.5 text-[12.5px] font-mono tabular font-medium">
            <span className="text-[#3fb950]">+{totalAdded}</span>
            <span className="text-[#f85149]">-{totalRemoved}</span>
          </div>
        </div>

        {/* Sağ Kontroller */}
        <div className="flex items-center gap-1.5 shrink-0">
          {/* Mavi Bölünmüş "İşle v" Butonu */}
          <div ref={actionRef} className="relative inline-flex items-center">
            <div className="inline-flex items-center rounded-full bg-[#3b76f6] text-white h-[30px] overflow-hidden shadow-sm">
              <button
                type="button"
                data-testid="review-commit-btn"
                disabled={displayedFiles.length === 0 || streaming}
                onClick={() => {
                  onAcceptAll?.(totalMutations, signature);
                  toast?.("Değişiklikler işlendi ve onaylandı.");
                }}
                className="h-full pl-3.5 pr-2.5 text-[12.5px] font-medium hover:bg-black/10 transition cursor-pointer disabled:opacity-50"
              >
                İşle
              </button>
              <button
                type="button"
                onClick={() => setActionPopOpen((v) => !v)}
                aria-label="İşlem seçenekleri"
                className="h-full px-2 border-l border-white/20 hover:bg-black/10 inline-flex items-center justify-center transition cursor-pointer"
              >
                <ChevronDown className="w-3.5 h-3.5" />
              </button>
            </div>
            {actionPopOpen && (
              <div className={`absolute right-0 top-9 w-[210px] rounded-xl py-1.5 z-50 ${popoverCls}`}>
                <button
                  type="button"
                  disabled={displayedFiles.length === 0}
                  onClick={() => {
                    setActionPopOpen(false);
                    onAcceptAll?.(totalMutations, signature);
                    toast?.("Değişiklikler onaylandı.");
                  }}
                  className={`w-full px-3 py-1.5 text-left text-[12.5px] inline-flex items-center gap-2 cursor-pointer transition disabled:opacity-40 ${rowHoverCls}`}
                >
                  <Check className="w-3.5 h-3.5 text-[#3fb950]" />
                  <span>Değişiklikleri onayla</span>
                </button>
                <button
                  type="button"
                  disabled={undoingAll || displayedFiles.length === 0 || streaming}
                  onClick={handleRevertAll}
                  className={`w-full px-3 py-1.5 text-left text-[12.5px] inline-flex items-center gap-2 text-[#f85149] cursor-pointer transition disabled:opacity-40 ${rowHoverCls}`}
                >
                  <Undo2 className="w-3.5 h-3.5" />
                  <span>{undoingAll ? "Geri alınıyor…" : "Tümünü geri al"}</span>
                </button>
              </div>
            )}
          </div>

          {/* ⋮ Seçenekler Menüsü (Görsel 3 ile birebir) */}
          <div ref={moreRef} className="relative">
            <button
              type="button"
              data-testid="review-more-btn"
              onClick={() => setMorePopOpen((v) => !v)}
              title="Görünüm seçenekleri"
              className={`w-7 h-7 rounded-lg inline-flex items-center justify-center text-[#9aa0ac] hover:text-current transition cursor-pointer ${rowHoverCls}`}
            >
              <MoreVertical className="w-4 h-4" />
            </button>
            {morePopOpen && (
              <div className={`absolute right-0 top-9 w-[238px] rounded-xl py-1.5 z-50 ${popoverCls}`}>
                <button
                  type="button"
                  onClick={() => {
                    setSplitView((v) => !v);
                    setMorePopOpen(false);
                  }}
                  className={`w-full px-3 py-2 text-left text-[13px] flex items-center justify-between gap-2 cursor-pointer transition ${rowHoverCls}`}
                >
                  <span className="inline-flex items-center gap-2.5">
                    <Columns2 className="w-4 h-4 opacity-75" />
                    <span>Bölünmüş farkı görüntüle</span>
                  </span>
                  {splitView && <Check className="w-3.5 h-3.5 text-[#3b82f6]" />}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setIgnoreWhitespace((v) => !v);
                    setMorePopOpen(false);
                  }}
                  className={`w-full px-3 py-2 text-left text-[13px] flex items-center justify-between gap-2 cursor-pointer transition ${rowHoverCls}`}
                >
                  <span className="inline-flex items-center gap-2.5">
                    <Space className="w-4 h-4 opacity-75" />
                    <span>Boşluk değişikliklerini gizle</span>
                  </span>
                  {ignoreWhitespace && <Check className="w-3.5 h-3.5 text-[#3b82f6]" />}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    toggleExpandAll();
                    setMorePopOpen(false);
                  }}
                  className={`w-full px-3 py-2 text-left text-[13px] flex items-center gap-2.5 cursor-pointer transition ${rowHoverCls}`}
                >
                  <ChevronsUpDown className="w-4 h-4 opacity-75" />
                  <span>{allExpanded ? "Tümünü daralt" : "Tümünü genişlet"}</span>
                </button>
              </div>
            )}
          </div>

          {/* 🔍 Arama */}
          <button
            type="button"
            onClick={() => {
              setSearchOpen((v) => !v);
              if (searchOpen) setSearchQuery("");
            }}
            title="Dosyalarda ara"
            className={`w-7 h-7 rounded-lg inline-flex items-center justify-center transition cursor-pointer ${
              searchOpen
                ? "bg-[#3b82f6]/20 text-[#60a5fa]"
                : `text-[#9aa0ac] hover:text-current ${rowHoverCls}`
            }`}
          >
            <Search className="w-4 h-4" />
          </button>

          {/* ≡ Tümünü Genişlet / Daralt */}
          <button
            type="button"
            onClick={toggleExpandAll}
            title={allExpanded ? "Tümünü daralt" : "Tümünü genişlet"}
            className={`w-7 h-7 rounded-lg inline-flex items-center justify-center text-[#9aa0ac] hover:text-current transition cursor-pointer ${rowHoverCls}`}
          >
            <ListCollapse className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Opsiyonel Arama Çubuğu */}
      {searchOpen && (
        <div className={`px-3 py-2 border-b shrink-0 ${borderCls}`}>
          <div
            className={`flex items-center gap-2 px-2.5 h-8 rounded-lg border ${
              isLight
                ? "bg-white border-black/[0.12]"
                : "bg-[#181a20] border-white/[0.10]"
            }`}
          >
            <Search className="w-3.5 h-3.5 text-[#8e939e] shrink-0" />
            <input
              type="text"
              autoFocus
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Dosya adı veya klasör yolu ara…"
              className="flex-1 bg-transparent text-[12.5px] outline-none placeholder:text-[#6f7480]"
            />
            {searchQuery && (
              <button
                type="button"
                onClick={() => setSearchQuery("")}
                className="text-[#8e939e] hover:text-current cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>
      )}

      {/* 3. Dosya Listesi ve Satır İçi Fark Akordeonları */}
      <div className={`flex-1 overflow-y-auto divide-y ${isLight ? "divide-black/[0.06]" : "divide-white/[0.05]"}`}>
        {displayedFiles.length === 0 ? (
          <div className="flex flex-col items-center justify-center h-full px-6 text-center text-[#8e939e] gap-2">
            <FileDiff className="w-7 h-7 opacity-40" />
            <div className="text-[13.5px] font-medium">
              {searchQuery ? "Eşleşen dosya bulunamadı" : "İncelenecek değişiklik yok"}
            </div>
            <div className="text-[12px] opacity-75 max-w-[260px]">
              Ajan dosya oluşturduğunda veya düzenlediğinde tüm satır farkları burada listelenir.
            </div>
            {!searchQuery && filterMode === "unprocessed" && allSessionFiles.length > 0 && (
              <button
                type="button"
                onClick={() => setFilterMode("all")}
                className="mt-2 px-3 py-1.5 rounded-lg text-[12px] font-medium bg-[#3b76f6] text-white hover:bg-[#3b76f6]/90 transition cursor-pointer"
              >
                Oturumdaki tüm {allSessionFiles.length} dosyayı göster
              </button>
            )}
          </div>
        ) : (
          displayedFiles.map((f) => {
            const { name, dir } = splitFilePath(f.path, f.name);
            const isExpanded = Boolean(expandedMap[f.path]);
            const isReverted = revertedPaths.has(f.path);
            const cacheEntry = diffCache[f.path];
            return (
              <div key={f.path} data-testid="review-file-item" className="flex flex-col">
                {/* Dosya Satırı */}
                <div
                  role="button"
                  tabIndex={0}
                  onClick={() => toggleFile(f.path)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      toggleFile(f.path);
                    }
                  }}
                  className={`group flex items-center justify-between gap-2 px-3 py-2.5 cursor-pointer transition ${
                    isExpanded
                      ? isLight
                        ? "bg-black/[0.04]"
                        : "bg-[#17191f]"
                      : rowHoverCls
                  }`}
                >
                  <div className="flex items-center gap-2 min-w-0 flex-1">
                    <FileTypeIcon filename={name} />
                    <span
                      className={`text-[13px] font-semibold shrink-0 ${
                        isReverted
                          ? "line-through opacity-55"
                          : isLight
                            ? "text-[#18181b]"
                            : "text-[#f0f2f6]"
                      }`}
                    >
                      {name}
                    </span>
                    {dir && (
                      <span className="text-[12px] text-[#7c828f] truncate">
                        {dir}
                      </span>
                    )}
                  </div>

                  <div className="flex items-center gap-2 shrink-0">
                    {!isReverted && (
                      <button
                        type="button"
                        onClick={(e) => handleRevertOne(e, f.path)}
                        title="Bu dosyayı geri al"
                        className="opacity-0 group-hover:opacity-100 w-6 h-6 rounded-md inline-flex items-center justify-center text-[#8e939e] hover:text-[#f85149] hover:bg-[#f85149]/15 transition cursor-pointer"
                      >
                        <Undo2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        api("/api/reveal-file", {
                          method: "POST",
                          body: JSON.stringify({ path: f.path }),
                        }).catch(() => {});
                      }}
                      title="Klasörde göster"
                      className={`opacity-0 group-hover:opacity-100 w-6 h-6 rounded-md inline-flex items-center justify-center text-[#8e939e] hover:text-current ${isLight ? "hover:bg-black/[0.07]" : "hover:bg-white/[0.08]"} transition cursor-pointer`}
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                    </button>
                    <span className="inline-flex items-center gap-1 text-[12px] font-mono tabular font-medium">
                      <span className="text-[#3fb950]">+{f.added || 0}</span>
                      <span className="text-[#f85149]">-{f.removed || 0}</span>
                    </span>
                    {isExpanded ? (
                      <ChevronDown className="w-3.5 h-3.5 text-[#7c828f]" />
                    ) : (
                      <ChevronRight className="w-3.5 h-3.5 text-[#7c828f]" />
                    )}
                  </div>
                </div>

                {/* Genişletilmiş Satır İçi Fark */}
                {isExpanded && (
                  <InlineDiffBody
                    file={f}
                    diffData={cacheEntry?.data}
                    loading={Boolean(cacheEntry?.loading)}
                    error={cacheEntry?.error || ""}
                    splitView={splitView}
                    ignoreWhitespace={ignoreWhitespace}
                    theme={theme}
                  />
                )}
              </div>
            );
          })
        )}
      </div>
    </section>
  );
}
