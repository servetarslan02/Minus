// Turların nokta sütunu.
export function OutlineDots({
  topCaps, visibleTurns, start, activeIdx, hoveredIdx, dotRefs, handleDotEnter, jumpTo, turns, textOf,
  bottomCaps,
}) {
  return (
    <div className="flex flex-col items-center gap-[5px] py-1.5 px-1">
      {topCaps > 0 && (
        <div className="flex flex-col items-center gap-[3px] mb-[2px]" aria-hidden="true">
          {Array.from({ length: topCaps }).map((_, idx) => (
            <span
              key={`cap-t-${idx}`}
              className="w-[3px] h-[10px] rounded-full bg-[var(--text-muted)]/45"
            />
          ))}
        </div>
      )}

      {visibleTurns.map((turn, offset) => {
        const turnIndex = start + offset;
        const isActive = turnIndex === activeIdx;
        const isHovered = turnIndex === hoveredIdx;
        return (
          <button
            key={turn.key}
            ref={(el) => {
              if (el) dotRefs.current.set(turnIndex, el);
              else dotRefs.current.delete(turnIndex);
            }}
            type="button"
            onMouseEnter={() => handleDotEnter(turnIndex)}
            onFocus={() => handleDotEnter(turnIndex)}
            onClick={() => jumpTo(turn, turnIndex)}
            aria-label={`${turnIndex + 1}/${turns.length}: ${textOf(turn.msgIdx)}`}
            className="w-4 h-[11px] flex items-center justify-center cursor-pointer"
          >
            <span
              className={`rounded-full transition-[width,height,background-color] duration-150 ${
                isHovered
                  ? "w-[9px] h-[9px] bg-[var(--text-secondary)] shadow-[0_0_8px_rgba(255,255,255,0.16)]"
                  : isActive
                    ? "w-[6.5px] h-[6.5px] bg-[var(--text-primary)] shadow-[0_0_8px_var(--accent-glow)]"
                    : "w-[5px] h-[5px] bg-[var(--text-muted)]/45"
              }`}
            />
          </button>
        );
      })}

      {bottomCaps > 0 && (
        <div className="flex flex-col items-center gap-[3px] mt-[2px]" aria-hidden="true">
          {Array.from({ length: bottomCaps }).map((_, idx) => (
            <span
              key={`cap-b-${idx}`}
              className="w-[3px] h-[10px] rounded-full bg-[var(--text-muted)]/45"
            />
          ))}
        </div>
      )}
    </div>
  );
}
