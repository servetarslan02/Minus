import ReviewPanel from '../review/ReviewPanel.jsx';

// Değişiklik paneli.
export function ReviewDrawer({
  fileSummary, allSessionFileSummary, reviewInitialPath, askConfirm, markPathsReverted,
  onAcceptOrDismissDiff, layout, setReviewWidth, streaming, theme, setReviewOpen, toast,
}) {
  return (
    <ReviewPanel
      files={fileSummary.files}
      allSessionFiles={allSessionFileSummary.files}
      initialExpandedPath={reviewInitialPath}
      revertedFiles={allSessionFileSummary.reverted}
      askConfirm={askConfirm}
      onMarkReverted={markPathsReverted}
      onAcceptAll={onAcceptOrDismissDiff}
      totalMutations={fileSummary.totalMutations}
      signature={fileSummary.signature}
      width={layout.paneWidth}
      onWidthWanted={setReviewWidth}
      streaming={streaming}
      theme={theme}
      onClose={() => setReviewOpen(false)}
      toast={toast}
    />
  );
}
