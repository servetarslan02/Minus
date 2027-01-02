import { useState } from 'react';
import { api } from '../../api.js';
import { isTodoDone } from '../../utils/chat/todos.js';

// Yapılacaklar sayfası.
export function useStudioTodos({ toast, setBusy }) {
  const [todosData, setTodosData] = useState({ todos: [], web_todos: [] });
  const [newTodoText, setNewTodoText] = useState("");

  // SYSTEM / LOGS / HOOKS
  const loadTodos = async () => {
    try {
      const d = await api("/api/todos");
      setTodosData(d || { todos: [], web_todos: [] });
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const addTodo = async () => {
    const text = newTodoText.trim();
    if (!text) return;
    setBusy("addTodo", true);
    try {
      await api("/api/todos", { method: "POST", body: JSON.stringify({ aciklama: text }) });
      setNewTodoText("");
      toast("Görev eklendi.");
      await loadTodos();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("addTodo", false);
    }
  };

  const toggleTodo = async (item) => {
    const id = item?.id;
    if (!id) return;
    const nextStatus = isTodoDone(item) ? "bekliyor" : "bitti";
    try {
      await api("/api/todos/update", {
        method: "POST",
        body: JSON.stringify({ id: String(id), durum: nextStatus }),
      });
      await loadTodos();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const deleteTodo = async (item) => {
    try {
      await api("/api/todos/delete", { method: "POST", body: JSON.stringify({ id: String(item.id) }) });
      await loadTodos();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const clearDoneTodos = async () => {
    try {
      const r = await api("/api/todos/clear", { method: "POST", body: JSON.stringify({ only_completed: true }) });
      toast(`${r.removed ?? 0} biten iş temizlendi.`);
      await loadTodos();
    } catch (e) {
      toast(e.message, "err");
    }
  };
  return {
    todosData, newTodoText, setNewTodoText, loadTodos, addTodo, toggleTodo, deleteTodo, clearDoneTodos,
  };
}
