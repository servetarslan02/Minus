import { useEffect } from "react";

// Klavye kısayolları, dışarı tıklayınca kapanan kutular ve komut listesinde kaydırma.
export function useGlobalShortcuts({
  modelPopOpen,
  setModelPopOpen,
  modelPopRef,
  svcPopOpen,
  setSvcPopOpen,
  svcPopRef,
  slashOpen,
  setSlashOpen,
  slashPopRef,
  slashBtnRef,
  setStudioOpen,
  setCmdOpen,
  setAtOpen,
  slashNavByKeyRef,
  inputRef,
  setPreviewArtifact,
  setRenamingId,
  slashIdx,
  newChatNow,
}) {
  useEffect(() => {
    const onKey = (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setStudioOpen(true);
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
        e.preventDefault();
        setCmdOpen((v) => !v);
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "n") {
        e.preventDefault();
        newChatNow();
      }
      // Açık pencere Esc'i kendisi işler; aynı basış arkasındaki ekranı da kapatmasın.
      if (e.key === "Escape" && !e.defaultPrevented) {
        setModelPopOpen(false);
        setSvcPopOpen(false);
        setSlashOpen(false);
        setAtOpen(false);
        setPreviewArtifact(null);
        setStudioOpen(false);
        setCmdOpen(false);
        setRenamingId(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    setModelPopOpen, setSvcPopOpen, setSlashOpen, setAtOpen, setPreviewArtifact, setStudioOpen, setCmdOpen, setRenamingId,
  ]);

  useEffect(() => {
    if (!modelPopOpen && !svcPopOpen && !slashOpen) return;
    const onOutsideClick = (e) => {
      if (modelPopOpen && modelPopRef.current && !modelPopRef.current.contains(e.target)) {
        setModelPopOpen(false);
      }
      if (svcPopOpen && svcPopRef.current && !svcPopRef.current.contains(e.target)) {
        setSvcPopOpen(false);
      }
      if (
        slashOpen &&
        slashPopRef.current &&
        !slashPopRef.current.contains(e.target) &&
        (!slashBtnRef.current || !slashBtnRef.current.contains(e.target)) &&
        (!inputRef.current || !inputRef.current.contains(e.target))
      ) {
        setSlashOpen(false);
      }
    };
    document.addEventListener("mousedown", onOutsideClick);
    return () => document.removeEventListener("mousedown", onOutsideClick);
  }, [
    modelPopOpen, svcPopOpen, slashOpen, modelPopRef, svcPopRef, slashPopRef, slashBtnRef, inputRef,
    setModelPopOpen, setSvcPopOpen, setSlashOpen,
  ]);

  useEffect(() => {
    if (!slashOpen || !slashNavByKeyRef.current) return;
    slashNavByKeyRef.current = false;
    const container = slashPopRef.current;
    if (!container) return;
    if (slashIdx === 0) {
      container.scrollTop = 0;
      return;
    }
    const el = container.querySelector(`[data-slash-idx="${slashIdx}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [slashOpen, slashIdx, slashNavByKeyRef, slashPopRef]);
}
