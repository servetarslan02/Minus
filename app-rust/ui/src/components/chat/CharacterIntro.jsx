import React, { useEffect, useState } from "react";
import { UserRound } from "lucide-react";
import { api } from "../../api.js";

/** Karakterle açılan sohbette karakterin adı ve ilk mesajı; boş sohbette karşılama ekranının yerine geçer. */
export default function CharacterIntro({ sessionId, empty, children }) {
  const [loaded, setLoaded] = useState(null);
  useEffect(() => {
    if (!sessionId) return;
    const request = new AbortController();
    api(`/api/sessions/${encodeURIComponent(sessionId)}/character`, { signal: request.signal })
      .then((r) => setLoaded({ sessionId, character: r.character || null }))
      .catch(() => {});
    return () => request.abort();
  }, [sessionId]);

  const character = sessionId && loaded?.sessionId === sessionId ? loaded.character : null;
  if (!character) return children;
  return (
    <>
      <div className="flex items-start gap-3">
        <span className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center shrink-0">
          <UserRound className="w-4 h-4 text-[var(--accent-text)]" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-semibold text-[var(--text-primary)] break-words">{character.name}</div>
          <div className="text-[11.5px] text-[var(--text-muted)]">Bu sohbet karakter kartıyla açıldı.</div>
          {character.first_message && (
            <div className="mt-2 text-[14px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words">{character.first_message}</div>
          )}
        </div>
      </div>
      {!empty && children}
    </>
  );
}
