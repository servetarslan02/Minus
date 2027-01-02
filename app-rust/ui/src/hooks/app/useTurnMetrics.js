import { useState } from 'react';

// Akan turun okuma/yazma ölçümleri.
export function useTurnMetrics({ slotSampleRef, turnRef }) {
  const [liveMetrics, setLiveMetrics] = useState({
    readTarget: 0,
    readDone: 0,
    cached: 0,
    readSpeed: 0,
    writeSpeed: 0,
    decoded: 0,
    reasonTokens: 0,
  });
  const resetTurnMetrics = () => {
    slotSampleRef.current = null;
    turnRef.current = {
      readTarget: 0,
      readDone: 0,
      cached: 0,
      readSpeed: 0,
      writeSpeed: 0,
      decoded: 0,
      reasonTokens: 0,
      wasProcessing: false,
      metricsStart: null,
      metricsPrev: null,
      metricsLast: null,
    };
    setLiveMetrics({
      readTarget: 0,
      readDone: 0,
      cached: 0,
      readSpeed: 0,
      writeSpeed: 0,
      decoded: 0,
      reasonTokens: 0,
    });
  };
  return { setLiveMetrics, resetTurnMetrics, liveMetrics };
}
