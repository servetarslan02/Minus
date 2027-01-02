import { readStored, readStoredJson, writeStored } from "../../utils/app/storage.js";
import { useCallback, useEffect, useMemo, useState } from "react";
import { resolveAcceptedMutationCount } from "../../utils/app/floatingDockLayout.js";
import { clampMarks, collectFileChanges, pathKey } from "../../utils/files/fileChanges.js";
// Değişiklik paneli, genel bakış ve kabul edilen ya da geri alınan dosyalar.
export function useReviewState({ sessionId, messages, browserOpen, setBrowserOpen, previewArtifact, setPreviewArtifact }) {
  // Geri alınan dosyalar: sohbet -> dosya -> geri alındığı andaki değişiklik sırası. Sohbet yeniden açılınca da durur.
  const [revertedBySession, setRevertedBySession] = useState(() => {
    const parsed = readStoredJson("minus_diff_reverted_v1", {});
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  });
  const [diffDismissedBySession, setDiffDismissedBySession] = useState(() => {
    const parsed = readStoredJson("minus_diff_dismissed_v1", {});
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  });
  const [reviewOpen, setReviewOpen] = useState(false);
  const [reviewInitialPath, setReviewInitialPath] = useState(null);
  const [overviewOpen, setOverviewOpenState] = useState(() => {
    return readStored("minus_overview_open_v1") !== "0";
  });
  const toggleOverviewOpen = useCallback(() => {
    setOverviewOpenState((prev) => {
      const next = !prev;
      writeStored("minus_overview_open_v1", next ? "1" : "0");
      return next;
    });
  }, []);

  const openReviewPanel = (focusPath = null) => {
    setBrowserOpen(false);
    setPreviewArtifact(null);
    setReviewInitialPath(focusPath || null);
    setReviewOpen(true);
  };

  useEffect(() => {
    if (browserOpen) {
      setReviewOpen(false);
    }
  }, [browserOpen]);

  useEffect(() => {
    if (previewArtifact) {
      setReviewOpen(false);
    }
  }, [previewArtifact]);

  const onAcceptOrDismissDiff = (acceptedCount, sig = "") => {
    const key = sessionId || "__none__";
    setDiffDismissedBySession((prev) => {
      const prevCnt = resolveAcceptedMutationCount(prev?.[key]);
      const nextCnt = Number.isFinite(acceptedCount) ? Math.max(prevCnt, Math.floor(acceptedCount)) : prevCnt;
      const next = { ...prev, [key]: { acceptedCount: nextCnt, sig } };
      writeStored("minus_diff_dismissed_v1", JSON.stringify(next));
      return next;
    });
  };
  const onMessagesCut = (sid, kept) => {
    const marks = clampMarks(resolveAcceptedMutationCount(diffDismissedBySession?.[sid]), revertedBySession[sid], kept);
    const store = (setter, name, value) =>
      setter((prev) => {
        if (!prev?.[sid]) return prev;
        const next = { ...prev, [sid]: value };
        writeStored(name, JSON.stringify(next));
        return next;
      });
    store(setDiffDismissedBySession, "minus_diff_dismissed_v1", { acceptedCount: marks.accepted, sig: "" });
    store(setRevertedBySession, "minus_diff_reverted_v1", marks.reverted);
  };
  const markPathsReverted = (paths) => {
    if (!Array.isArray(paths) || !paths.length) return;
    const key = sessionId || "__none__";
    setRevertedBySession((prev) => {
      const next = { ...prev, [key]: { ...prev[key], ...Object.fromEntries(paths.map((p) => [pathKey(p), fileSummary.totalMutations])) } };
      writeStored("minus_diff_reverted_v1", JSON.stringify(next));
      return next;
    });
  };
  useEffect(() => {
    setReviewOpen(false);
    setReviewInitialPath(null);
  }, [sessionId]);
  const acceptedCount = resolveAcceptedMutationCount(diffDismissedBySession?.[sessionId || "__none__"]);
  const reverted = revertedBySession[sessionId || "__none__"];
  const fileSummary = useMemo(
    () => collectFileChanges(messages, { skip: acceptedCount, reverted }),
    [messages, acceptedCount, reverted]
  );
  const allSessionFileSummary = useMemo(
    () => collectFileChanges(messages, { reverted }),
    [messages, reverted]
  );

  return {
    reviewOpen, setReviewOpen, reviewInitialPath, overviewOpen, toggleOverviewOpen, openReviewPanel,
    onAcceptOrDismissDiff, onMessagesCut, markPathsReverted, fileSummary, allSessionFileSummary,
  };
}
