import { useSystemPage } from './useSystemPage.js';
import { useStudioTodos } from './useStudioTodos.js';
import { useStudioNotes } from './useStudioNotes.js';

export function useStudioNotesSystem({ setBusy, toast }) {
  const {
    notes, noteName, setNoteName, noteContent, setNoteContent, savedNote, newNote, loadNotes, openNote,
    noteVersions, openNoteVersion, saveNote, deleteNote,
  } = useStudioNotes({ setBusy, toast });

  const {
    todosData, newTodoText, setNewTodoText, loadTodos, addTodo, toggleTodo, deleteTodo, clearDoneTodos,
  } = useStudioTodos({ toast, setBusy });

  const {
    psCmd, setPsCmd, psOut, setPsOut, logs, logName, logQ, setLogQ, logContent, loadLogs, openLog, runPs,
  } = useSystemPage({ setBusy, toast });

  return {
    notes, noteName, setNoteName, noteContent, setNoteContent,
    todosData, newTodoText, setNewTodoText,
    psCmd, setPsCmd, psOut, setPsOut,
    logs, logName, logQ, setLogQ, logContent,
    savedNote, newNote, loadNotes, openNote, noteVersions, openNoteVersion, saveNote, deleteNote, loadTodos, addTodo, toggleTodo, deleteTodo, clearDoneTodos,
    loadLogs, openLog, runPs,
  };
}
