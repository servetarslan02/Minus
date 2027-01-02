import { sessionUrl } from "../../../utils/app/sessionUrl.js";
import { useEffect, useRef, useState } from "react";
import { api } from "../../../api.js";
import { sessionTitle } from "../../../utils/chat/chatHelpers.js";

// Sohbet silme onay kutusunun durumu: yeri, dosya sayısı ve kapanışı.
export function useDeletePopover() {
  const confirmDelReqRef = useRef(0);
  const popoverRef = useRef(null);
  const cancelRef = useRef(null);
  const [delPop, setDelPop] = useState(null);

  const closeDelPop = () => {
    confirmDelReqRef.current += 1;
    setDelPop(null);
  };

  const delPopOpen = Boolean(delPop);
  useEffect(() => {
    if (!delPopOpen) return;
    cancelRef.current?.focus();
    const onKey = (e) => {
      if (e.key === "Escape") closeDelPop();
    };
    const onPointerDown = (e) => {
      if (popoverRef.current && !popoverRef.current.contains(e.target)) {
        closeDelPop();
      }
    };
    const onResize = () => closeDelPop();
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("resize", onResize);
    };
  }, [delPopOpen]);

  const openDelPopover = async (s, anchorEl) => {
    if (delPop?.id === s.id) {
      closeDelPop();
      return;
    }
    const r = anchorEl?.getBoundingClientRect?.();
    const popW = 240;
    const popH = 152;
    const left = r
      ? Math.min(Math.max(12, r.right + 12), Math.max(12, window.innerWidth - popW - 12))
      : 276;
    const top = r
      ? Math.min(Math.max(12, r.top - 12), Math.max(12, window.innerHeight - popH - 12))
      : 120;
    const reqId = ++confirmDelReqRef.current;
    setDelPop({
      id: s.id,
      title: sessionTitle(s),
      left,
      top,
      fileCount: 0,
      totalBytes: 0,
      exists: false,
      checking: true,
      deleteFiles: false,
    });
    try {
      const sb = await api(sessionUrl(s.id, "/sandbox"));
      if (confirmDelReqRef.current !== reqId) return;
      const fileCount = Number(sb?.file_count || 0);
      const totalBytes = Number(sb?.total_bytes || 0);
      const exists = Boolean(sb?.exists);
      setDelPop((prev) =>
        prev && prev.id === s.id
          ? { ...prev, fileCount, totalBytes, exists, checking: false }
          : prev
      );
    } catch {
      if (confirmDelReqRef.current !== reqId) return;
      setDelPop((prev) =>
        prev && prev.id === s.id ? { ...prev, checking: false } : prev
      );
    }
  };

  return { delPop, setDelPop, popoverRef, cancelRef, closeDelPop, openDelPopover };
}
