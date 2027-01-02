import { useState, useCallback, useEffect } from 'react';
import { useReviewState } from '../session/useReviewState.js';
import { fitLayout } from '../../utils/app/floatingDockLayout.js';

// İnceleme paneli, yan panel genişlikleri ve kenar çubuğu.
export function useAppLayout({ sessionId, messages, browserOpen, setBrowserOpen, viewportW, sbWanted, setSbWanted, setSbPeek }) {
  const [previewArtifact, setPreviewArtifact] = useState(null);
  const [compareOpen, setCompareOpen] = useState(false);
  const {
    reviewOpen, setReviewOpen, reviewInitialPath, overviewOpen, toggleOverviewOpen, openReviewPanel,
    onAcceptOrDismissDiff, onMessagesCut, markPathsReverted, fileSummary, allSessionFileSummary,
  } = useReviewState({ sessionId, messages, browserOpen, setBrowserOpen, previewArtifact, setPreviewArtifact });
  const [rightPaneWidth, setRightPaneWidth] = useState(520);
  const [reviewWidth, setReviewWidth] = useState(0);
  const [artifactWidth, setArtifactWidth] = useState(0);
  const layout = fitLayout({
    viewportW,
    sidebarOpen: sbWanted,
    paneWidth: previewArtifact ? artifactWidth || 540 : browserOpen ? rightPaneWidth : reviewOpen ? reviewWidth || 540 : 0,
  });
  const sbOpen = sbWanted && layout.sidebarFits;
  const sidebarFits = layout.sidebarFits;
  const setSbOpen = useCallback(
    (open) => {
      if (sidebarFits) setSbWanted(open);
      else setSbPeek(open);
    },
    [sidebarFits]
  );
  useEffect(() => setSbPeek(false), [sidebarFits, sessionId]);
  return {
    setPreviewArtifact, layout, onMessagesCut, reviewOpen, previewArtifact, openReviewPanel,
    toggleOverviewOpen, overviewOpen, sbOpen, setSbOpen, fileSummary, onAcceptOrDismissDiff,
    setCompareOpen, compareOpen, setRightPaneWidth, allSessionFileSummary, reviewInitialPath,
    markPathsReverted, setReviewWidth, setReviewOpen, setArtifactWidth,
  };
}
