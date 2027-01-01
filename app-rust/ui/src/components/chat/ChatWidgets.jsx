import React, { useEffect, useRef, useState } from "react";
import { Activity, Check, Copy, ListTodo, NotebookPen, ShieldCheck } from "lucide-react";
import { formatDuration } from "../../utils/chatHelpers.js";
export function LiveElapsed({ startTs }) {
  const [mountedAt] = useState(() => Date.now());
  const [now, setNow] = useState(mountedAt);
  useEffect(() => {
    const iv = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(iv);
  }, []);
  const elapsedMs = Math.max(0, now - (startTs || mountedAt));
  return <span>{formatDuration(elapsedMs, { showZero: true })}</span>;
}

export function CopyBtn({ text }) {
  const [ok, setOk] = useState(false);
  const timerRef = useRef(null);
  useEffect(() => () => clearTimeout(timerRef.current), []);
  const handleCopy = async () => {
    const val = text || "";
    try {
      await navigator.clipboard.writeText(val);
    } catch {
      try {
        const ta = document.createElement("textarea");
        ta.value = val;
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        document.execCommand("copy");
        ta.remove();
      } catch {}
    }
    setOk(true);
    clearTimeout(timerRef.current);
    timerRef.current = setTimeout(() => setOk(false), 1400);
  };
  return (
    <button
      type="button"
      onClick={handleCopy}
      className="inline-flex items-center gap-1.5 px-2 py-1 rounded-md text-[12px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
    >
      {ok ? (
        <Check className="w-3.5 h-3.5 text-[var(--success-text)]" />
      ) : (
        <Copy className="w-3.5 h-3.5" />
      )}
      {ok ? "Kopyalandı" : "Kopyala"}
    </button>
  );
}

export function AutoScrollPane({ as: Tag = "div", contentKey, className = "", children }) {
  const paneRef = useRef(null);
  const stickRef = useRef(true);
  const lastTopRef = useRef(0);
  const lockUntilRef = useRef(0);

  const handleScroll = () => {
    const el = paneRef.current;
    if (!el) return;
    const now = Date.now();
    const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (el.scrollTop < lastTopRef.current - 1) {
      stickRef.current = false;
      lockUntilRef.current = now + 280;
    } else if (el.scrollTop > lastTopRef.current + 1 && dist <= 12 && now >= lockUntilRef.current) {
      stickRef.current = true;
    }
    lastTopRef.current = el.scrollTop;
  };

  const handleWheel = (e) => {
    if (e.deltaY < 0) {
      stickRef.current = false;
      lockUntilRef.current = Date.now() + 280;
    }
  };

  useEffect(() => {
    const el = paneRef.current;
    if (el && stickRef.current && Date.now() >= lockUntilRef.current) {
      el.scrollTop = el.scrollHeight;
      lastTopRef.current = el.scrollTop;
    }
  }, [contentKey]);

  return (
    <Tag ref={paneRef} onScroll={handleScroll} onWheel={handleWheel} className={className}>
      {children}
    </Tag>
  );
}

export const QUICK_PROMPTS = [
  { title: "Sistem durumu", desc: "Ekran kartı, bellek ve motorlar", cmd: "/durum", icon: Activity, tone: "blue" },
  { title: "Windows bakımı", desc: "Temizlik ve hız denetimi", cmd: "/bakim", icon: ShieldCheck, tone: "green" },
  { title: "Notlarım", desc: "Kaydettiğin notlar", cmd: "/notlar", icon: NotebookPen, tone: "violet" },
  { title: "Yapılacaklar", desc: "Açık işlerin", cmd: "/yapilacaklar", icon: ListTodo, tone: "amber" },
];
