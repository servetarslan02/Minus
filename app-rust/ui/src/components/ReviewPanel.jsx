import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronRight, ChevronsUpDown, Columns2, FolderOpen, Loader2, Search, Space, Undo2, X } from "lucide-react";
import { Highlight } from "prism-react-renderer";
import { Tabs } from "radix-ui";
import { api } from "../api.js";
import { detectPrismLang, getVsCodeChrome } from "../utils/codeTheme.js";
import { foldTr } from "../utils/chatHelpers.js";
import { countRows, lineDiff, newestFirst, shortDir, toolDiffRows } from "../utils/fileChanges.js";
import { Counts } from "./chat/ToolActivity.jsx";
import FileChangeMark from "./FileChangeMark.jsx";
import SidePanel, { PanelButton, PanelMenu } from "./SidePanel.jsx";
import { Button } from "./ui.jsx";

const MAX_HIGHLIGHT_CHARS = 200_000;
const CONTEXT = 3;

/** Değişmeyen uzun bölümleri katlar. `opened`: katın başlangıcı -> baştan ve sondan açılan satır sayısı. */
export function foldRows(rows, opened = {}) {
  const near = new Uint8Array(rows.length);
  rows.forEach((r, i) => {
    if (r.type !== "ctx") near.fill(1, Math.max(0, i - CONTEXT), i + CONTEXT + 1);
  });
  if (!near.includes(1)) near.fill(1, 0, 40);
  const parts = [];
  for (let i = 0; i < rows.length; ) {
    let j = i;
    while (j < rows.length && near[j] === near[i]) j += 1;
    if (near[i]) parts.push({ from: i, to: j });
    else {
      const extra = opened[i] || 0;
      const top = Math.min(j, i + extra);
      const bottom = Math.max(top, j - extra);
      // Birkaç satır için katlamaya değmez.
      if (bottom - top <= 4) parts.push({ from: i, to: j });
      else {
        if (top > i) parts.push({ from: i, to: top });
        parts.push({ fold: i, count: bottom - top, from: top, to: bottom });
        if (bottom < j) parts.push({ from: bottom, to: j });
      }
    }
    i = j;
  }
  return parts;
}

/** Yan yana görünüm: silinen ve yerine gelen satırlar karşılıklı durur. */
export function pairRows(rows) {
  const pairs = [];
  for (let i = 0; i < rows.length; ) {
    if (rows[i].type === "ctx") {
      pairs.push([rows[i], rows[i]]);
      i += 1;
      continue;
    }
    const dels = [];
    const adds = [];
    while (i < rows.length && rows[i].type !== "ctx") (rows[i].type === "del" ? dels : adds).push(rows[i++]);
    for (let k = 0; k < Math.max(dels.length, adds.length); k++) pairs.push([dels[k] || null, adds[k] || null]);
  }
  return pairs;
}

function diffRows(file, data, ignoreWhitespace) {
  if (data && typeof data.after === "string") {
    if (data.has_snapshot) return lineDiff(data.before || "", data.after, { ignoreWhitespace });
    if (file.kind === "created") return lineDiff("", data.after);
  }
  return toolDiffRows(file.toolDiff);
}

const DiffBody = React.memo(function DiffBody({ file, rows, split, theme }) {
  const [opened, setOpened] = useState({});
  const parts = useMemo(() => foldRows(rows, opened), [rows, opened]);
  const code = useMemo(() => rows.map((r, at) => Object.assign(r, { at }).text).join("\n"), [rows]);
  const digits = String(rows.reduce((n, r) => Math.max(n, r.oldLine || 0, r.newLine || 0), 1)).length + 1;
  const lang = code.length > MAX_HIGHLIGHT_CHARS ? "plain" : detectPrismLang(file.path);

  return (
    <Highlight theme={getVsCodeChrome(theme).prismTheme} code={code} language={lang}>
      {({ tokens, getTokenProps }) => {
        const text = (r) => (r.text ? (tokens[r.at] || []).map((tok, i) => <span key={i} {...getTokenProps({ token: tok })} />) : " ");
        const num = (n) => <span className="code-num" style={{ width: `${digits}ch` }}>{n ?? ""}</span>;
        const half = (r, side) => (
          <div className="code-row" data-type={r ? r.type : "none"}>
            {num(r && (side ? r.newLine : r.oldLine))}
            <span className="code-text code-wrap">{r ? text(r) : " "}</span>
          </div>
        );
        return (
          <div className="code-view overflow-x-auto">
            <div className={split ? "" : "code-rows-wide"}>
              {parts.map((p) =>
                p.fold !== undefined ? (
                  <div key={`k${p.from}`} className="code-fold">
                    <button type="button" onClick={() => setOpened((o) => ({ ...o, [p.fold]: (o[p.fold] || 0) + 20 }))}>20 satır aç</button>
                    <button type="button" onClick={() => setOpened((o) => ({ ...o, [p.fold]: rows.length }))}>{p.count.toLocaleString("tr-TR")} değişmeyen satırı göster</button>
                  </div>
                ) : split ? (
                  pairRows(rows.slice(p.from, p.to)).map(([a, b], i) => (
                    <div key={`s${p.from + i}`} className="code-split">{half(a, 0)}{half(b, 1)}</div>
                  ))
                ) : (
                  rows.slice(p.from, p.to).map((r) => (
                    <div key={r.at} className="code-row" data-type={r.type}>
                      {num(r.type === "del" ? r.oldLine : r.newLine)}
                      <span className="code-sign">{r.type === "add" ? "+" : r.type === "del" ? "−" : ""}</span>
                      <span className="code-text">{text(r)}</span>
                    </div>
                  ))
                )
              )}
            </div>
          </div>
        );
      }}
    </Highlight>
  );
});

function FileDiff({ file, entry, ignoreWhitespace, split, theme }) {
  const rows = useMemo(() => diffRows(file, entry?.data, ignoreWhitespace), [file, entry?.data, ignoreWhitespace]);
  const note = (text, tone = "") => <p className={`px-4 py-3 text-[12.5px] ${tone || "text-[var(--text-muted)]"}`}>{text}</p>;
  if (!entry || (entry.loading && !entry.data)) return <p className="px-4 py-3 flex items-center gap-2 text-[12.5px] text-[var(--text-muted)]"><Loader2 className="w-3.5 h-3.5 animate-spin" /> Fark yükleniyor…</p>;
  if (file.kind === "deleted" && file.since == null) return note("Dosya silindi. Silinmeden önceki hâli saklanmadığı için buradan geri getirilemez.");
  if (!rows.length) {
    if (entry.error) return note(entry.error, "text-[var(--danger-text)]");
    if (file.kind === "renamed") return note(`Dosyanın içi değişmedi. Eski yolu: ${file.from}`);
    return note(ignoreWhitespace ? "Boşluk dışında değişiklik yok." : "Dosyayı bir komut değiştirdi. Önceki hâli saklanmadığı için satır farkı gösterilemiyor.");
  }
  return <DiffBody file={file} rows={rows} split={split} theme={theme} />;
}

const FILTERS = [
  ["pending", "Onay bekleyen", "Onay bekleyen değişiklik yok."],
  ["all", "Tümü", "Bu sohbette dosya değişmedi."],
  ["reverted", "Geri alınan", "Geri alınan dosya yok."],
];

export default function ReviewPanel({
  files = [], allSessionFiles = [], revertedFiles = [], initialExpandedPath = null, onMarkReverted, onAcceptAll, totalMutations = 0, signature = "",
  width, onWidthWanted, streaming = false, theme = "dark", onClose, askConfirm, toast,
}) {
  const [filter, setFilter] = useState(() => (files.length === 0 && allSessionFiles.length > 0 ? "all" : "pending"));
  const [query, setQuery] = useState(null);
  const [split, setSplit] = useState(false);
  const [ignoreWhitespace, setIgnoreWhitespace] = useState(false);
  const [busy, setBusy] = useState(false);
  const [cache, setCache] = useState({});
  const wantedRef = useRef(new Set());
  const listRef = useRef(null);

  const lists = { pending: files, all: [...allSessionFiles, ...revertedFiles], reverted: revertedFiles };
  const revertedKeys = new Set(revertedFiles.map((f) => f.key));
  const q = foldTr((query || "").trim());
  const shown = newestFirst(lists[filter]).filter((f) => !q || foldTr(f.path).includes(q));

  // Az dosya varsa farkları açık gelir; istenen dosya her durumda açıktır.
  const [open, setOpen] = useState(() => {
    const first = initialExpandedPath ? [initialExpandedPath] : files.length <= 3 ? files.map((f) => f.path) : [];
    return Object.fromEntries(first.map((p) => [p, true]));
  });
  useEffect(() => {
    if (!initialExpandedPath) return;
    setOpen((o) => ({ ...o, [initialExpandedPath]: true }));
    const row = [...(listRef.current?.children || [])].find((el) => el.dataset.path === initialExpandedPath);
    row?.scrollIntoView?.({ block: "start" });
  }, [initialExpandedPath]);

  // Aynı dosya yeniden değişince (`seq`) fark da yeniden alınır; yenisi gelene kadar eskisi ekranda kalır.
  const load = useCallback(async (file) => {
    const version = `${file.key}:${file.seq}`;
    if (wantedRef.current.has(version)) return;
    wantedRef.current.add(version);
    setCache((c) => ({ ...c, [file.key]: { ...c[file.key], loading: true } }));
    let next;
    try {
      const since = file.since != null ? `&since=${file.since}` : "";
      const data = await api(`/api/file-history/diff?path=${encodeURIComponent(file.path)}${since}`);
      next = data?.ok ? { data, counts: data.has_snapshot ? countRows(lineDiff(data.before || "", data.after || "")) : null } : { error: data?.error || "Dosya farkı alınamadı." };
    } catch (e) {
      wantedRef.current.delete(version);
      next = { error: `Dosya farkı alınamadı: ${e.message || "bağlantı hatası"}` };
    }
    setCache((c) => ({ ...c, [file.key]: next }));
  }, []);
  useEffect(() => {
    for (const f of shown) if (open[f.path]) load(f);
  });

  const counts = (f) => cache[f.key]?.counts || f;
  const total = shown.reduce((n, f) => ({ added: n.added + counts(f).added, removed: n.removed + counts(f).removed }), { added: 0, removed: 0 });
  const allOpen = shown.length > 0 && shown.every((f) => open[f.path]);
  const undoable = shown.filter((f) => f.undoable && !revertedKeys.has(f.key));

  const revert = async (list) => {
    if (busy || !list.length) return;
    if (list.length > 1 && askConfirm) {
      const yes = await askConfirm({ title: "Dosyaları geri al", description: `${list.length} dosya, Minus değiştirmeden önceki hâline döner.`, confirmText: `${list.length} dosyayı geri al`, cancelText: "Vazgeç", tone: "danger" });
      if (yes !== true) return;
    }
    setBusy(true);
    try {
      const since = Object.fromEntries(list.filter((f) => f.since != null).map((f) => [f.path, f.since]));
      const res = await api("/api/undo/revert-files", { method: "POST", body: JSON.stringify({ paths: list.map((f) => f.path), since }) });
      const done = res?.reverted || [];
      if (done.length) onMarkReverted?.(done);
      if (res?.ok && done.length === list.length) toast?.(done.length > 1 ? `${done.length} dosya geri alındı.` : "Dosya geri alındı.");
      else {
        const errors = (res?.errors || []).join("\n") || res?.error || "Geri alınacak kayıt bulunamadı.";
        toast?.(done.length ? `${done.length} dosya geri alındı, ${list.length - done.length} dosya alınamadı:\n${errors}` : errors, "err");
      }
    } catch (e) {
      toast?.(`Geri alınamadı: ${e.message}`, "err");
    } finally {
      setBusy(false);
    }
  };

  const toolbar = (
    <>
      <Tabs.List aria-label="Dosya süzgeci" className="panel-tabs">
        {FILTERS.map(([id, label]) => (
          <Tabs.Trigger key={id} value={id}>
            {label}
            {lists[id].length > 0 && <span className="tabular opacity-60">{lists[id].length}</span>}
          </Tabs.Trigger>
        ))}
      </Tabs.List>
      <div className="ml-auto flex items-center gap-0.5 shrink-0">
        <PanelButton icon={Search} label="Dosya ara" active={query !== null} onClick={() => setQuery((v) => (v === null ? "" : null))} />
        <PanelMenu
          label="Görünüm ve işlemler"
          items={[
            { id: "split", label: "Yan yana göster", icon: Columns2, checked: split, onSelect: () => setSplit((v) => !v) },
            { id: "space", label: "Boşluk farklarını gizle", icon: Space, checked: ignoreWhitespace, onSelect: () => setIgnoreWhitespace((v) => !v) },
            { id: "expand", label: allOpen ? "Tümünü kapat" : "Tümünü aç", icon: ChevronsUpDown, onSelect: () => setOpen(allOpen ? {} : Object.fromEntries(shown.map((f) => [f.path, true]))) },
            null,
            { id: "undo", label: "Tümünü geri al", icon: Undo2, danger: true, disabled: busy || streaming || !undoable.length, onSelect: () => revert(undoable) },
          ]}
        />
        <Button
          variant="primary"
          data-testid="review-commit-btn"
          disabled={!files.length || streaming}
          title={streaming ? "Yanıt bitince onaylayabilirsin" : undefined}
          onClick={() => {
            onAcceptAll?.(totalMutations, signature);
            toast?.("Değişiklikler onaylandı.");
          }}
        >
          <Check className="w-3.5 h-3.5" /> Onayla
        </Button>
      </div>
    </>
  );

  return (
    <Tabs.Root value={filter} onValueChange={setFilter} className="contents">
    <SidePanel
      testId="review-panel"
      title="Değişiklikler"
      meta={<Counts {...total} className="text-[12px]" />}
      width={width}
      onWidthWanted={onWidthWanted}
      storageKey="minus_review_width_v1"
      onClose={onClose}
      toolbar={toolbar}
    >
      {query !== null && (
        <div className="panel-search">
          <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <input autoFocus value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), setQuery(null))} placeholder="Dosya ya da klasör adı" aria-label="Dosya ara" />
          {query && <PanelButton icon={X} label="Aramayı temizle" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => setQuery("")} />}
        </div>
      )}
      <Tabs.Content key={filter} value={filter} ref={listRef} tabIndex={-1} className="flex-1 min-h-0 overflow-y-auto outline-none">
        {shown.length === 0 && (
          <div className="panel-empty">
            <p>{q ? `"${query.trim()}" ile eşleşen dosya yok.` : FILTERS.find(([id]) => id === filter)[2]}</p>
            {!q && filter === "pending" && lists.all.length > 0 && <Button variant="secondary" onClick={() => setFilter("all")}>Sohbetteki {lists.all.length} dosyayı göster</Button>}
          </div>
        )}
        {shown.map((f) => {
          const isOpen = Boolean(open[f.path]);
          const isReverted = revertedKeys.has(f.key);
          // Eski kayıt üstüne yazmayı "yeni dosya" sayar; sunucuda önceki hâli varsa dosya yeni değildir.
          const mark = f.kind === "created" && cache[f.key]?.data?.has_snapshot ? { ...f, kind: "modified" } : f;
          return (
            <article key={f.key} data-testid="review-file-item" data-path={f.path} className="review-file">
              <div className="review-file-head group">
                <button type="button" aria-expanded={isOpen} onClick={() => setOpen((o) => ({ ...o, [f.path]: !o[f.path] }))} title={f.path} className="review-file-toggle">
                  <ChevronRight className={`w-3.5 h-3.5 shrink-0 text-[var(--text-muted)] transition-transform ${isOpen ? "rotate-90" : ""}`} aria-hidden="true" />
                  <FileChangeMark file={mark} />
                  <span className={`shrink-0 max-w-[70%] truncate text-[13px] text-[var(--text-primary)] ${isReverted || f.kind === "deleted" ? "line-through opacity-60" : ""}`}>{f.name}</span>
                  <span className="truncate text-[12px] text-[var(--text-muted)]">{shortDir(f.path)}</span>
                </button>
                <span className="flex items-center gap-0.5 shrink-0 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100">
                  {f.undoable && !isReverted && <PanelButton icon={Undo2} label="Bu dosyayı geri al" danger disabled={busy || streaming} className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => revert([f])} />}
                  {f.kind !== "deleted" && (
                    <PanelButton icon={FolderOpen} label="Klasörde göster" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => api("/api/reveal-file", { method: "POST", body: JSON.stringify({ path: f.path }) }).catch((e) => toast?.(`Klasör açılamadı: ${e.message}`, "err"))} />
                  )}
                </span>
                <Counts added={counts(f).added} removed={counts(f).removed} className="text-[12px]" />
              </div>
              {isOpen && <FileDiff file={f} entry={cache[f.key]} ignoreWhitespace={ignoreWhitespace} split={split} theme={theme} />}
            </article>
          );
        })}
      </Tabs.Content>
    </SidePanel>
    </Tabs.Root>
  );
}
