import { useEffect, useRef, useState } from "react";
import { createScrollLatch, onContainerScroll, onContentGrowth, onProgrammaticScrollToBottom, onUserUpwardIntent, onUserWheel } from "../../utils/stream/scrollLatch.js";

const followTop = (el) => (el.dataset.home ? 0 : el.scrollHeight);

// Sohbet akışının alta yapışık kalması; kullanıcı yukarı kaydırınca bırakır.
export function useChatScroll({
  scrollRef,
  chatContentRef,
  messages,
  streaming,
}) {
  const atBottomRef = useRef(true);
  const scrollLatchRef = useRef(null);
  if (!scrollLatchRef.current) {
    scrollLatchRef.current = createScrollLatch();
  }
  const [showScrollDown, setShowScrollDown] = useState(false);

  const syncAtBottom = (val) => {
    atBottomRef.current = val;
    if (scrollLatchRef.current) {
      scrollLatchRef.current.atBottom = val;
      if (val) scrollLatchRef.current.upwardLockUntil = 0;
    }
  };

  const scrollToBottom = (behavior = "smooth") => {
    const el = scrollRef.current;
    if (!el) return;
    syncAtBottom(true);
    setShowScrollDown(false);
    if (behavior === "smooth") {
      el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
      onProgrammaticScrollToBottom(scrollLatchRef.current, el.scrollHeight);
    } else {
      el.scrollTop = el.scrollHeight;
      onProgrammaticScrollToBottom(scrollLatchRef.current, el.scrollTop);
    }
  };

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const latch = scrollLatchRef.current;
    latch.lastScrollTop = el.scrollTop;

    const handleScroll = () => {
      // Dışarıdan atBottomRef.current = true yapıldıysa (yeni mesaj / sohbet açılışı) eşitle
      if (atBottomRef.current && !latch.atBottom && Date.now() >= latch.upwardLockUntil) {
        latch.atBottom = true;
      }
      const res = onContainerScroll(latch, {
        scrollTop: el.scrollTop,
        scrollHeight: el.scrollHeight,
        clientHeight: el.clientHeight,
      });
      atBottomRef.current = res.atBottom;
      setShowScrollDown(res.showScrollDown);
    };

    const handleWheel = (e) => {
      if (onUserWheel(latch, e.deltaY)) {
        atBottomRef.current = false;
        const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
        if (dist > 40) setShowScrollDown(true);
      }
    };

    let touchStartY = null;
    const handleTouchStart = (e) => {
      touchStartY = e.touches?.[0]?.clientY ?? null;
    };
    const handleTouchMove = (e) => {
      const y = e.touches?.[0]?.clientY;
      if (touchStartY !== null && y !== undefined && y > touchStartY + 4) {
        onUserUpwardIntent(latch);
        atBottomRef.current = false;
      }
    };

    el.addEventListener("scroll", handleScroll, { passive: true });
    el.addEventListener("wheel", handleWheel, { passive: true });
    el.addEventListener("touchstart", handleTouchStart, { passive: true });
    el.addEventListener("touchmove", handleTouchMove, { passive: true });

    const contentEl = chatContentRef.current;
    let ro = null;
    if (contentEl && typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(() => {
        if (atBottomRef.current && latch.atBottom) {
          el.scrollTop = followTop(el);
          latch.lastScrollTop = el.scrollTop;
          setShowScrollDown(false);
        } else {
          const { showScrollDown: nextShow } = onContentGrowth(latch, {
            scrollTop: el.scrollTop,
            scrollHeight: el.scrollHeight,
            clientHeight: el.clientHeight,
          });
          setShowScrollDown(nextShow);
        }
      });
      ro.observe(contentEl);
    }
    return () => {
      el.removeEventListener("scroll", handleScroll);
      el.removeEventListener("wheel", handleWheel);
      el.removeEventListener("touchstart", handleTouchStart);
      el.removeEventListener("touchmove", handleTouchMove);
      ro?.disconnect();
    };
  }, [scrollRef, chatContentRef]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const latch = scrollLatchRef.current;
    if (atBottomRef.current && Date.now() >= latch.upwardLockUntil) {
      latch.atBottom = true;
      el.scrollTop = followTop(el);
      latch.lastScrollTop = el.scrollTop;
      setShowScrollDown(false);
    } else {
      const { showScrollDown: nextShow } = onContentGrowth(latch, {
        scrollTop: el.scrollTop,
        scrollHeight: el.scrollHeight,
        clientHeight: el.clientHeight,
      });
      setShowScrollDown(nextShow);
    }
  }, [messages, streaming, scrollRef]);

  return { atBottomRef, showScrollDown, setShowScrollDown, scrollToBottom };
}
