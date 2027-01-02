import { useState, useRef, useEffect } from 'react';

// Kartın açılıp kapanması.
export function useContextCard({ sessionId }) {
  const [hovered, setHovered] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [compactFeedback, setCompactFeedback] = useState(null);
  const wrapRef = useRef(null);
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  useEffect(() => {
    setCompactFeedback(null);
  }, [sessionId]);

  useEffect(() => {
    if (!pinned) return;
    const onDocClick = (e) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target)) setPinned(false);
    };
    const onKey = (e) => {
      if (e.key === "Escape") setPinned(false);
    };
    document.addEventListener("mousedown", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, [pinned]);
  return {
    hovered, pinned, wrapRef, setHovered, setPinned, compactFeedback, setCompactFeedback, sessionIdRef,
  };
}
