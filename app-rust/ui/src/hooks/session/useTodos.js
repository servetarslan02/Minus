import { useEffect, useState } from "react";
import { api } from "../../api.js";
// Sohbetin ajan planı.
export function useTodos({ sessionId, activeSessionRef, toast }) {
  const [todos, setTodos] = useState([]);
  // Her sohbetin kendi ayrı ajan planı vardır; sohbet değiştiğinde yalnızca o sohbetin aktif planı yüklenir.
  useEffect(() => {
    setTodos([]);
    if (!sessionId) return;
    let cancelled = false;
    api(`/api/todos?session_id=${encodeURIComponent(sessionId)}`)
      .then((d) => {
        if (cancelled) return;
        const list = Array.isArray(d?.todos) ? d.todos : [];
        const hasPending = list.some((it) => String(it.durum || "").toLowerCase() !== "bitti");
        if (hasPending) {
          setTodos(list);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  const clearAllTodos = async () => {
    const reqSid = activeSessionRef.current || sessionId;
    let prevTodos = [];
    setTodos((prev) => {
      prevTodos = prev;
      return [];
    });
    try {
      await api("/api/todos/clear", {
        method: "POST",
        body: JSON.stringify({ only_completed: false, session_id: reqSid || undefined }),
      });
      toast("Plan temizlendi.");
    } catch (e) {
      if ((activeSessionRef.current || sessionId) === reqSid) {
        setTodos(prevTodos);
      }
      toast(`Plan temizlenemedi: ${e.message}`, "err");
    }
  };

  return { todos, setTodos, clearAllTodos };
}
