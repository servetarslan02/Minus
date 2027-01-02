import { useEffect, useState } from "react";
// Dosya sürüklenirken gösterilen alan; bırakma olayı gelmese de kapanır.
export function useDragOver() {
  const [dragOver, setDragOver] = useState(false);
  useEffect(() => {
    if (!dragOver) return;
    const clear = () => setDragOver(false);
    const onKey = (e) => {
      if (e.key === "Escape") clear();
    };
    const onMouseMove = (e) => {
      if (e.buttons === 0) clear();
    };
    window.addEventListener("dragend", clear, true);
    window.addEventListener("drop", clear, true);
    window.addEventListener("blur", clear);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", clear, true);
    window.addEventListener("mousemove", onMouseMove, true);
    document.addEventListener("visibilitychange", clear);
    return () => {
      window.removeEventListener("dragend", clear, true);
      window.removeEventListener("drop", clear, true);
      window.removeEventListener("blur", clear);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", clear, true);
      window.removeEventListener("mousemove", onMouseMove, true);
      document.removeEventListener("visibilitychange", clear);
    };
  }, [dragOver]);

  return [dragOver, setDragOver];
}
