import React from "react";
import { motion } from "framer-motion";
import { Pencil, Undo2 } from "lucide-react";
import { Button, UserAvatar } from "../ui.jsx";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";
import { CopyBtn } from "./ChatWidgets.jsx";

export default function UserMessageBubble({ m, idx, ctx }) {
  const {
    editingIdx, editDraft, setEditDraft, saveEditAndResend, cancelEditMessage,
    streaming, startEditMessage, rewindMessage,
  } = ctx;
  return (
    <motion.div
      key={idx}
      initial={{ opacity: 0, y: 10, scale: 0.99 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={{ duration: 0.2, ease: EASE_OUT_EXPO }}
      className="flex items-start justify-end gap-3 group min-w-0"
    >
      <div className="flex-1 min-w-0 flex flex-col items-end gap-1.5">
        <div className="flex items-center gap-2 h-4 leading-none">
          {m.meta?.saat ? (
            <span className="text-[10.5px] font-mono tabular text-[var(--text-muted)]">
              {m.meta.saat}
            </span>
          ) : null}
          <span className="glass-heading text-[13px] font-semibold tracking-[-0.01em]">
            Sen
          </span>
        </div>
        {editingIdx === idx ? (
          <div className="glass-panel w-full max-w-[92%] rounded-2xl border-[var(--accent-border)] p-3.5 space-y-2.5">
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
              <span className="text-[11px] text-[var(--text-muted)] mr-auto">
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
            <div className="glass-user-bubble max-w-[78%] rounded-2xl rounded-tr-[6px] px-4 py-2.5 text-[var(--text-primary)] text-[14.5px] leading-relaxed whitespace-pre-wrap break-words">
              {m.image && (
                <img
                  src={m.image}
                  alt="ek"
                  className="max-h-60 rounded-xl mb-2.5 border border-[var(--border)] shadow-md"
                />
              )}
              {m.content}
            </div>
            <div className="inline-flex items-center gap-1 opacity-0 group-hover:opacity-100 focus-within:opacity-100 transition">
              <button
                type="button"
                disabled={streaming}
                onClick={() => startEditMessage(idx)}
                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
                title="Mesajı düzenle ve yeniden gönder"
              >
                <Pencil className="w-3 h-3" />
                Düzenle
              </button>
              <button
                type="button"
                disabled={streaming}
                onClick={() => rewindMessage(idx)}
                className="inline-flex items-center gap-1 px-2 py-1 rounded-lg text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-40 cursor-pointer transition"
                title="Mesajı geri al ve yazma kutusuna taşı"
              >
                <Undo2 className="w-3 h-3" />
                Geri Al
              </button>
              <CopyBtn text={String(m.content || "")} />
            </div>
          </>
        )}
      </div>
      <UserAvatar size={30} className="mt-0.5 rounded-[10px] shrink-0" />
    </motion.div>
  );
}
