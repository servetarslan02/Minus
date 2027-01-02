import { watchSize } from "../../../utils/app/watchSize.js";
import { useEffect } from 'react';
import { MIN_GUTTER_PX } from './ChatOutline.jsx';

// Kenar boşluğunu ve görünen turu izler.
export function useOutlineScroll({ scrollRef, setFits, setHoveredIdx, turns, hidden, setActiveIdx }) {
  useEffect(() => {
    const scroller = scrollRef?.current;
    if (!scroller) return;

    const measureGutter = () => {
      const contentEl = scroller.firstElementChild;
      if (!contentEl) {
        setFits(false);
        return;
      }
      const scrollerRect = scroller.getBoundingClientRect();
      const contentRect = contentEl.getBoundingClientRect();
      const gutter = contentRect.left - scrollerRect.left;
      const enough = scrollerRect.width >= 560 && gutter >= MIN_GUTTER_PX;
      setFits(enough);
      if (!enough) setHoveredIdx(null);
    };

    measureGutter();

    const ro = typeof ResizeObserver !== "undefined" ? watchSize(measureGutter) : null;
    ro?.observe(scroller);
    const contentEl = scroller.firstElementChild;
    if (contentEl) {
      ro?.observe(contentEl);
      contentEl.addEventListener("transitionend", measureGutter);
    }
    window.addEventListener("resize", measureGutter);

    return () => {
      ro?.disconnect();
      if (contentEl) contentEl.removeEventListener("transitionend", measureGutter);
      window.removeEventListener("resize", measureGutter);
    };
  }, [scrollRef, turns.length, hidden]);

  // Aktif (görünür) kullanıcı turunu takip et
  useEffect(() => {
    const scroller = scrollRef?.current;
    if (!scroller || turns.length < 2) return;

    let raf = 0;
    const updateActive = () => {
      raf = 0;
      const scrollerRect = scroller.getBoundingClientRect();
      const anchorY = scrollerRect.top + 120;
      const nodes = scroller.querySelectorAll("[data-chat-turn]");
      let bestMsgIdx = -1;

      for (const el of nodes) {
        const rect = el.getBoundingClientRect();
        if (rect.top <= anchorY) {
          bestMsgIdx = Number(el.getAttribute("data-chat-turn"));
        } else {
          break;
        }
      }

      // En alta kaydırıldıysa son turu aktif yap
      if (scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 48) {
        setActiveIdx(turns.length - 1);
        return;
      }

      if (bestMsgIdx < 0 && nodes.length > 0) {
        bestMsgIdx = Number(nodes[0].getAttribute("data-chat-turn"));
      }

      if (bestMsgIdx >= 0) {
        let found = -1;
        for (let i = turns.length - 1; i >= 0; i -= 1) {
          if (turns[i].msgIdx <= bestMsgIdx) {
            found = i;
            break;
          }
        }
        setActiveIdx(found >= 0 ? found : 0);
      }
    };

    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(updateActive);
    };

    updateActive();
    scroller.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      scroller.removeEventListener("scroll", onScroll);
      if (raf) cancelAnimationFrame(raf);
    };
  }, [turns, scrollRef]);
}
