import React, { useMemo, useState } from "react";
import { Check, ListTodo, Trash2 } from "lucide-react";
import { isTodoDone, todoText } from "../../../utils/chat/todos.js";
import { Button } from "../../common/ui.jsx";
import { EmptyState, IconButton, PageActions, Tabs } from "../common/StudioPrimitives.jsx";

const EMPTY = {
  open: ["Açık iş kalmadı", "Yeni bir iş eklemek için yukarıya yaz."],
  done: ["Henüz biten iş yok", "İşaretlediğin işler buraya gelir."],
  all: ["Listen boş", "Yukarıya yazıp Enter'a bas. Asistan da sohbette buraya iş ekleyebilir."],
};

export default function TodosPage({ todosData, newTodoText, setNewTodoText, addTodo, toggleTodo, deleteTodo, clearDoneTodos, isBusy }) {
  const [filter, setFilter] = useState("all");
  const todos = useMemo(() => [todosData?.todos, todosData?.web_todos].flatMap((x) => (Array.isArray(x) ? x : [])), [todosData]);
  const done = todos.filter(isTodoDone).length;
  const shown = todos.filter((t) => filter === "all" || isTodoDone(t) === (filter === "done"));
  const canAdd = !isBusy("addTodo") && Boolean(newTodoText?.trim());
  const [title, desc] = EMPTY[todos.length ? filter : "all"];
  return (
    <>
      <PageActions>{done > 0 && <Button size="md" variant="secondary" onClick={clearDoneTodos}>Bitenleri temizle</Button>}</PageActions>
      <div className="flex gap-2">
        <input className="ui-input flex-1 min-w-0 !h-[46px] !text-[14.5px] !px-4" value={newTodoText} onChange={(e) => setNewTodoText(e.target.value)} onKeyDown={(e) => e.key === "Enter" && canAdd && addTodo()} placeholder="Ne yapılacak?" aria-label="Yeni iş" />
        <Button size="md" variant="primary" className="!h-[46px] !px-5" disabled={!canAdd} onClick={addTodo}>Ekle</Button>
      </div>
      <div className="flex flex-col gap-2">
        {todos.length > 0 && (
          <div className="flex items-center gap-3 mb-2 text-[13px] text-[var(--text-secondary)] tabular">
            <div className="st-bar flex-1"><i style={{ width: `${(done / todos.length) * 100}%` }} /></div>
            {todos.length} işten {done} tanesi bitti
          </div>
        )}
        <Tabs value={filter} onChange={setFilter} label="İşleri süz" options={[{ value: "all", label: "Hepsi", count: todos.length }, { value: "open", label: "Açık", count: todos.length - done }, { value: "done", label: "Biten", count: done }]} />
        {!shown.length ? (
          <EmptyState icon={ListTodo} title={title} desc={desc} />
        ) : (
          <div className="st-list">
            {shown.map((item, i) => {
              const ok = isTodoDone(item);
              return (
                <div key={item?.id ?? i} className="st-row st-todo" data-done={ok || undefined}>
                  <button type="button" role="checkbox" aria-checked={ok} onClick={() => toggleTodo(item)}>
                    <span aria-hidden="true">{ok && <Check className="w-3.5 h-3.5" strokeWidth={3} />}</span>
                    {todoText(item)}
                  </button>
                  {item?.id != null && <div className="st-row-tools"><IconButton danger icon={Trash2} label="İşi sil" onClick={() => deleteTodo(item)} /></div>}
                </div>
              );
            })}
          </div>
        )}
      </div>
    </>
  );
}
