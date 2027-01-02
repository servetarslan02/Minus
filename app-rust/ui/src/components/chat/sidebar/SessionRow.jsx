import React from "react";
import { Archive, ArchiveRestore, Loader2, Pencil, Star, Trash2 } from "lucide-react";
import { activityMs, shortAge } from "../../../utils/app/sessionGroups.js";
import { sessionTitle } from "../../../utils/chat/chatHelpers.js";

const dayAndTime = new Intl.DateTimeFormat("tr-TR", { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });
const fullTime = (s) => dayAndTime.format(activityMs(s));

// Kenar çubuğundaki tek görüşme satırı.
export default function SessionRow({ s, sessionId, renamingId, renameDraft, setRenameDraft, renameEscRef, commitRenameSession, cancelRenameSession, openSession, isSessRunning, isSessUnread, archivedIds, toggleStarSession, startRenameSession, toggleArchiveSession, delPop, openDelPopover }) {
    const active = sessionId === s.id;
    const isRunning = isSessRunning(s);
    const isCompletedUnread = isSessUnread(s);
    const isRenaming = renamingId === s.id;
    const title = sessionTitle(s);
    const age = shortAge(s);

    return (
      <div
        data-session-running={isRunning ? "true" : "false"}
        aria-current={active ? "page" : undefined}
        role={isRenaming ? undefined : "button"}
        tabIndex={isRenaming ? undefined : 0}
        title={isRenaming ? undefined : s.match ? `${title}\n…${s.match}…` : title}
        onKeyDown={(e) => {
          if (isRenaming || e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
          e.preventDefault();
          openSession(s.id);
        }}
        onClick={() => {
          if (!isRenaming) openSession(s.id);
        }}
        data-deleting={delPop?.id === s.id || undefined}
        className="sb-row group"
      >
        {isRenaming ? (
          <div
            className="flex items-center gap-1 flex-1 min-w-0"
            onClick={(e) => e.stopPropagation()}
          >
            <input
              autoFocus
              aria-label="Görüşmenin yeni adı"
              onFocus={(e) => e.target.select()}
              value={renameDraft}
              onChange={(e) => setRenameDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  renameEscRef.current = true;
                  commitRenameSession(s);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  renameEscRef.current = true;
                  cancelRenameSession();
                }
              }}
              onBlur={() => {
                if (renameEscRef.current) {
                  renameEscRef.current = false;
                  return;
                }
                commitRenameSession(s);
              }}
              className="w-full min-w-0 bg-[var(--bg-canvas)] border border-[var(--accent-border)] rounded-md px-2 py-0.5 text-[12.5px] text-[var(--text-primary)] outline-none"
            />
          </div>
        ) : (
          <>
            <span className="truncate flex-1 min-w-0 flex items-center gap-2">
              {Boolean(s.starred) && (
                <Star className="w-3 h-3 fill-current text-[var(--warning)] shrink-0" />
              )}
              <span className="truncate">{title}</span>
            </span>

            {isRunning ? (
              <span className="shrink-0 group-hover:hidden group-focus-within:hidden">
                <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--live)]" aria-label="Çalışıyor" />
              </span>
            ) : isCompletedUnread ? (
              <span
                className="w-2 h-2 rounded-full bg-[var(--live)] shrink-0 group-hover:hidden group-focus-within:hidden"
                title="Yanıt hazır"
              />
            ) : age ? (
              <span
                className="text-[12px] tabular text-[var(--text-muted)] shrink-0 group-hover:hidden group-focus-within:hidden"
                title={`Son çalışma: ${fullTime(s)}`}
              >
                {age}
              </span>
            ) : null}

            <div
              className={`${
                delPop?.id === s.id ? "flex" : "hidden group-hover:flex group-focus-within:flex"
              } items-center gap-0.5 shrink-0`}
            >
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  toggleStarSession(s);
                }}
                className={`sb-act ${s.starred ? "!text-[var(--warning)]" : ""}`}
                aria-label={s.starred ? "Yıldızı kaldır" : "Yıldızla"}
                title={s.starred ? "Yıldızı kaldır" : "Yıldızla"}
              >
                <Star className={`w-3.5 h-3.5 ${s.starred ? "fill-current" : ""}`} />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  startRenameSession(s);
                }}
                className="sb-act"
                aria-label="Yeniden adlandır"
                title="Yeniden adlandır"
              >
                <Pencil className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  toggleArchiveSession?.(s);
                }}
                className="sb-act"
                aria-label={archivedIds.includes(s.id) ? "Arşivden çıkar" : "Arşivle"}
                title={archivedIds.includes(s.id) ? "Arşivden çıkar" : "Arşivle"}
              >
                {archivedIds.includes(s.id) ? (
                  <ArchiveRestore className="w-3.5 h-3.5" />
                ) : (
                  <Archive className="w-3.5 h-3.5" />
                )}
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  openDelPopover(s, e.currentTarget);
                }}
                className="sb-act"
                data-danger
                aria-label="Sohbeti sil"
                title="Sohbeti sil"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          </>
        )}
      </div>
    );
}
