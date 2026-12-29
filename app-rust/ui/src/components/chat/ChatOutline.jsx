import React, { useEffect, useMemo, useState } from "react";

function cleanTitle(raw, maxLen = 34) {
  const line = String(raw || "")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/^#+\s*/, "")
    .split(/\r?\n/)
    .map((l) => l.trim())
    .find((l) => l.length > 0);
  if (!line) return "Mesaj";
  const single = line.replace(/\s+/g, " ").trim();
  return single.length > maxLen ? `${single.slice(0, maxLen - 1)}…` : single;
}

function extractHeadings(markdown) {
  const text = String(markdown || "");
  if (!text) return [];
  const out = [];
  let inCode = false;
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (line.startsWith("```")) {
      inCode = !inCode;
      continue;
    }
    if (inCode) continue;
    const m = /^(#{1,3})\s+(.+)$/.exec(line);
    if (m) {
      const title = cleanTitle(m[2].replace(/\*\*|__/g, ""), 30);
      if (title && title.length >= 2) {
        out.push({ title, raw: m[2].trim() });
      }
      if (out.length >= 3) break;
    }
  }
  return out;
}

export default function ChatOutline({ messages = [], scrollRef, hidden = false }) {
  const [activeKey, setActiveKey] = useState("");

  const items = useMemo(() => {
    const list = [];
    messages.forEach((m, idx) => {
      if (m.role === "user") {
        const txt = typeof m.content === "string" ? m.content : "";
        list.push({
          key: `u-${idx}`,
          msgIdx: idx,
          kind: "turn",
          title: cleanTitle(txt, 34),
        });
      } else if (m.role === "assistant") {
        const heads = extractHeadings(m.content);
        heads.forEach((h, hIdx) => {
          list.push({
            key: `h-${idx}-${hIdx}`,
            msgIdx: idx,
            kind: "heading",
            headingText: h.raw,
            title: h.title,
          });
        });
      }
    });
    return list;
  }, [messages]);

  useEffect(() => {
    const scroller = scrollRef?.current;
    if (!scroller || items.length < 2) return;

    let raf = 0;
    const updateActive = () => {
      raf = 0;
      const topLine = scroller.getBoundingClientRect().top + 110;
      const nodes = scroller.querySelectorAll("[data-chat-turn]");
      let bestIdx = -1;
      for (const el of nodes) {
        const rect = el.getBoundingClientRect();
        if (rect.top <= topLine) {
          bestIdx = Number(el.getAttribute("data-chat-turn"));
        } else {
          break;
        }
      }
      if (bestIdx < 0 && nodes.length > 0) {
        bestIdx = Number(nodes[0].getAttribute("data-chat-turn"));
      }
      if (bestIdx >= 0) {
        const match =
          items.find((it) => it.kind === "turn" && it.msgIdx === bestIdx) ||
          items.find((it) => it.msgIdx === bestIdx) ||
          [...items].reverse().find((it) => it.msgIdx <= bestIdx);
        if (match) setActiveKey(match.key);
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
  }, [items, scrollRef]);

  if (items.length < 2) return null;

  const jumpTo = (item) => {
    const scroller = scrollRef?.current;
    if (!scroller) return;
    const msgEl = scroller.querySelector(`[data-chat-turn="${item.msgIdx}"]`);
    if (!msgEl) return;

    let target = msgEl;
    if (item.kind === "heading" && item.headingText) {
      const needle = item.headingText.replace(/\*\*|__/g, "").trim().toLocaleLowerCase("tr-TR");
      const headings = msgEl.querySelectorAll("h1, h2, h3");
      for (const h of headings) {
        if ((h.textContent || "").trim().toLocaleLowerCase("tr-TR").includes(needle.slice(0, 24))) {
          target = h;
          break;
        }
      }
    }

    target.scrollIntoView({ behavior: "smooth", block: "start" });
    setActiveKey(item.key);
  };

  if (hidden) return null;

  return (
    <nav
      aria-label="Sohbet Başlıkları"
      className="hidden xl:flex flex-col gap-0.5 absolute left-3 top-1/2 -translate-y-1/2 z-20 w-44 max-h-[58vh] overflow-y-auto select-none"
      style={{ scrollbarWidth: "none" }}
    >
      {items.map((it) => {
        const isActive = activeKey === it.key;
        const isTurn = it.kind === "turn";
        return (
          <button
            key={it.key}
            type="button"
            onClick={() => jumpTo(it)}
            title={it.title}
            className={`group text-left flex items-center gap-2 py-1 pr-2 rounded-lg transition-colors cursor-pointer border-0 ${
              isTurn ? "pl-1.5" : "pl-4"
            } ${
              isActive
                ? "bg-[var(--accent-soft)]/55"
                : "bg-transparent hover:bg-[var(--bg-hover)]"
            }`}
          >
            <span
              className={`shrink-0 rounded-full transition-all duration-200 ${
                isActive
                  ? "w-3 h-[2px] bg-[var(--accent)]"
                  : isTurn
                    ? "w-1.5 h-[1.5px] bg-[var(--text-muted)]/70 group-hover:w-2.5 group-hover:bg-[var(--text-primary)]"
                    : "w-1 h-[1px] bg-[var(--text-muted)]/55 group-hover:w-2 group-hover:bg-[var(--text-primary)]"
              }`}
            />
            <span
              className={`truncate leading-snug transition-colors ${
                isTurn ? "text-[11.5px]" : "text-[10.5px]"
              } ${
                isActive
                  ? "text-[var(--text-primary)] font-medium"
                  : "text-[var(--text-secondary)]/80 group-hover:text-[var(--text-primary)]"
              }`}
            >
              {it.title}
            </span>
          </button>
        );
      })}
    </nav>
  );
}
