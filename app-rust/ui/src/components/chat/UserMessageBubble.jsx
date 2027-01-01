import React from "react";
import { motion } from "framer-motion";
import { Pencil, Undo2 } from "lucide-react";
import { Button } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { CopyBtn } from "./ChatWidgets.jsx";

export default function UserMessageBubble({ m, idx, ctx }) {
  const {
    editingIdx,
    editDraft,
    setEditDraft,
    saveEditAndResend,
    cancelEditMessage,
    streaming,
    startEditMessage,
    rewindMessage,
  } = ctx;

  return (
    <motion.div
      key={idx}
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.18, ease: EASE_OUT_EXPO }}
      className="relative flex flex-col items-end group min-w-0"
    >
      {editingIdx === idx ? (
        <div className="w-full max-w-[92%] rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-surface)] p-3.5 space-y-2.5">
          <textarea
            autoFocus
            value={editDraft}
            onChange={(e) => setEditDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") cancelEditMessage();
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                e.preventDefault();
                if (editDraft.trim() && !streaming) saveEditAndResend(idx);
              }
            }}
            rows={Math.min(8, Math.max(2, editDraft.split("\n").length + 1))}
            className="ui-input w-full resize-y rounded-xl px-3.5 py-2.5 text-[14px] leading-relaxed"
          />
          <div className="flex items-center justify-end gap-2">
            <span className="text-[12px] text-[var(--text-muted)] mr-auto">
              Bu mesajdan sonrası yenilenecek · Ctrl+Enter gönderir
            </span>
            <Button size="xs" variant="ghost" onClick={cancelEditMessage} className="!h-8 !rounded-xl">
              İptal
            </Button>
            <Button
              size="xs"
              variant="primary"
              disabled={!editDraft.trim() || streaming}
              onClick={() => saveEditAndResend(idx)}
              className="!h-8 !rounded-xl"
            >
              Kaydet ve Gönder
            </Button>
          </div>
        </div>
      ) : (
        <>
          <div className="max-w-[82%] rounded-[18px] bg-[var(--user-bubble-bg)] border border-[var(--border-subtle)] px-4 py-2.5 text-[var(--text-primary)] text-[14px] leading-[1.6] whitespace-pre-wrap break-words">
            {m.image && (
              <img
                src={m.image}
                alt="ek"
                className="max-h-60 rounded-xl mb-2.5 border border-[var(--border)]"
              />
            )}
            {m.content}
          </div>
          <div className="absolute top-full right-0 z-10 inline-flex items-center gap-1 pt-0.5 pr-1 opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition-opacity">
            {m.meta?.saat ? (
              <span className="text-[12px] font-mono tabular text-[var(--text-muted)] mr-1">
                {m.meta.saat}
              </span>
            ) : null}
            <button
              type="button"
              disabled={streaming}
              onClick={() => startEditMessage(idx)}
              className="inline-flex items-center gap-1 px-1.5 py-1 rounded-md text-[12px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
              title="Mesajı düzenle ve yeniden gönder"
            >
              <Pencil className="w-3 h-3" />
              Düzenle
            </button>
            <button
              type="button"
              disabled={streaming}
              onClick={() => rewindMessage(idx)}
              className="inline-flex items-center gap-1 px-1.5 py-1 rounded-md text-[12px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
              title="Mesajı geri al ve yazma kutusuna taşı"
            >
              <Undo2 className="w-3 h-3" />
              Geri Al
            </button>
            <CopyBtn text={String(m.content || "")} />
          </div>
        </>
      )}
    </motion.div>
  );
}
