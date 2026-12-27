/**
 * Sohbet akışı sırasında otomatik aşağı kaydırma (auto-scroll) kilidi.
 * Kullanıcı tek bir yukarı hareketle (wheel, scrollbar sürükleme, touch, PageUp)
 * anında kilitten çıkabilmeli; yalnızca gerçekten en alta (<=16px) aşağı inerek
 * döndüğünde veya "Aşağı in" düğmesine bastığında tekrar yapışmalıdır.
 */
export const REATTACH_THRESHOLD_PX = 16;
export const SHOW_BUTTON_THRESHOLD_PX = 120;
export const UPWARD_LOCK_MS = 280;

export function createScrollLatch() {
  return {
    atBottom: true,
    lastScrollTop: 0,
    upwardLockUntil: 0,
  };
}

export function onUserWheel(state, deltaY, now = Date.now()) {
  if (deltaY < 0) {
    state.atBottom = false;
    state.upwardLockUntil = now + UPWARD_LOCK_MS;
    return true; // yukarı kaydırma algılandı
  }
  return false;
}

export function onUserUpwardIntent(state, now = Date.now()) {
  state.atBottom = false;
  state.upwardLockUntil = now + UPWARD_LOCK_MS;
}

export function onContainerScroll(state, { scrollTop, scrollHeight, clientHeight }, now = Date.now()) {
  const dist = Math.max(0, scrollHeight - scrollTop - clientHeight);
  const movedUp = scrollTop < state.lastScrollTop - 1;
  const movedDown = scrollTop > state.lastScrollTop + 1;
  state.lastScrollTop = scrollTop;

  if (movedUp) {
    state.atBottom = false;
    state.upwardLockUntil = now + UPWARD_LOCK_MS;
  } else if (state.atBottom) {
    // Zaten en alttayken içerik büyümeden uzaklaşıldıysa çöz
    if (dist > REATTACH_THRESHOLD_PX * 2) {
      state.atBottom = false;
    }
  } else if (movedDown && dist <= REATTACH_THRESHOLD_PX && now >= state.upwardLockUntil) {
    // Kullanıcı bilerek aşağı kaydırıp en alta ulaştıysa tekrar yapış
    state.atBottom = true;
  }

  const showScrollDown = !state.atBottom && dist > 40 && scrollHeight > clientHeight + SHOW_BUTTON_THRESHOLD_PX;
  return { atBottom: state.atBottom, showScrollDown, dist };
}

export function onProgrammaticScrollToBottom(state, scrollTop) {
  state.atBottom = true;
  state.upwardLockUntil = 0;
  state.lastScrollTop = scrollTop;
}

export function onContentGrowth(state, { scrollTop, scrollHeight, clientHeight }) {
  if (state.atBottom) {
    return { shouldScrollToBottom: true, showScrollDown: false };
  }
  const dist = Math.max(0, scrollHeight - scrollTop - clientHeight);
  const showScrollDown = dist > 40 && scrollHeight > clientHeight + SHOW_BUTTON_THRESHOLD_PX;
  return { shouldScrollToBottom: false, showScrollDown };
}
