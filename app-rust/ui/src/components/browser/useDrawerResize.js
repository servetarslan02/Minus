import { useEffect } from 'react';

// Panel genişliğini sürükleyerek değiştirme.
export function useDrawerResize({ draggingRef, setResizing, syncLayout, onResize, setExpanded, schedule, syncLayoutNow }) {
  const startResize = (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    draggingRef.current = true;
    setResizing(true);
    try { e.currentTarget.setPointerCapture?.(e.pointerId); } catch {}
    // Sürükleme sırasında Win32 WebView2 fare olaylarını çalmasın diye geçici gizle
    syncLayout(true);
  };

  const onResizeMove = (e) => {
    if (!draggingRef.current) return;
    if (e.buttons === 0) {
      endResize(e);
      return;
    }
    const minW = 360;
    const maxW = Math.max(minW, Math.round(window.innerWidth * 0.78));
    const next = Math.max(minW, Math.min(maxW, Math.round(window.innerWidth - e.clientX)));
    onResize?.(next);
    setExpanded(next >= Math.round(window.innerWidth * 0.62));
  };

  const endResize = (e) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    setResizing(false);
    try { e?.currentTarget?.releasePointerCapture?.(e.pointerId); } catch {}
    schedule(() => syncLayoutNow(false), 30);
  };

  useEffect(() => {
    const onGlobalUp = () => {
      if (draggingRef.current) {
        draggingRef.current = false;
        setResizing(false);
        schedule(() => syncLayoutNow(false), 30);
      }
    };
    window.addEventListener("pointerup", onGlobalUp);
    window.addEventListener("pointercancel", onGlobalUp);
    window.addEventListener("blur", onGlobalUp);
    return () => {
      window.removeEventListener("pointerup", onGlobalUp);
      window.removeEventListener("pointercancel", onGlobalUp);
      window.removeEventListener("blur", onGlobalUp);
    };
  }, [syncLayoutNow, schedule]);
  return { startResize, onResizeMove, endResize };
}
