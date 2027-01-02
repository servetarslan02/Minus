/**
 * Boyut değişince `onResize`'ı bir sonraki karede bir kez çağırır. Aynı karede yeniden ölçüp yerleşimi
 * değiştirmek tarayıcıda "ResizeObserver loop" uyarısına ve boşa ikinci hesaba yol açar.
 */
export function watchSize(onResize) {
  let frame = 0;
  const seen = new ResizeObserver(() => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      onResize();
    });
  });
  return {
    observe: (element) => seen.observe(element),
    disconnect() {
      cancelAnimationFrame(frame);
      frame = 0;
      seen.disconnect();
    },
  };
}
