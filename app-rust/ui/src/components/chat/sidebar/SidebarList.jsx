import { FIRST, STEP } from './ChatSidebar.jsx';

// Sohbet listesi.
export function SidebarList({
  delPop, closeDelPop, sbFilter, setSbFilter, runningSessions, renderSessionRow, idleGroups, moreStars,
  rest, count, setCount, visibleSessions, sbSearch,
}) {
  return (
    <div onScroll={delPop ? closeDelPop : undefined} className="sb-list">
      {sbFilter !== "all" && (
        <div className="sb-filtered">
          <span>{sbFilter === "starred" ? "Yalnız yıldızlılar" : "Yalnız arşiv"}</span>
          <button type="button" onClick={() => setSbFilter("all")}>Tümünü göster</button>
        </div>
      )}

      {runningSessions.length > 0 && (
        <section aria-label="Çalışıyor">
          <h3>Çalışıyor</h3>
          {runningSessions.map((s) => renderSessionRow(s))}
        </section>
      )}

      {idleGroups.map(([name, items]) => (
        <section key={name} aria-label={name}>
          <h3>{name}</h3>
          {items.map((s) => renderSessionRow(s))}
          {name === "Yıldızlı" && moreStars > 0 && (
            <button type="button" onClick={() => setSbFilter("starred")} className="sb-more">{moreStars} yıldızlı daha</button>
          )}
        </section>
      ))}
      {(rest.length > count || count > FIRST) && (
        <button type="button" onClick={() => setCount((n) => (rest.length > n ? n + STEP : FIRST))} className="sb-more">
          {rest.length > count ? `${Math.min(STEP, rest.length - count)} görüşme daha` : "Daha az göster"}
        </button>
      )}
      {visibleSessions.length === 0 && (
        <p className="sb-empty">
          {sbSearch ? "Eşleşen görüşme yok." : sbFilter === "archived" ? "Arşivde görüşme yok." : sbFilter === "starred" ? "Yıldızlı görüşme yok." : "Henüz görüşme yok."}
        </p>
      )}
    </div>
  );
}
