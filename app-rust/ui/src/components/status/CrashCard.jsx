import React from "react";

/**
 * Ekran çizilemediğinde görünen kart. Uygulamanın öteki parçaları da bozulmuş olabilir; bu yüzden yalnız renk
 * değişkenlerini ve ortak düğme sınıflarını kullanır, başka bileşen çağırmaz.
 */
export default function CrashCard({ title, text, detail, action, onAction, full = false }) {
  return (
    <div role="alert" className={full ? "crash" : "crash-corner"}>
      <section className="crash-card">
        <h1>{title}</h1>
        <p>{text}</p>
        {detail && (
          <details>
            <summary>Ayrıntı</summary>
            <pre>{detail}</pre>
          </details>
        )}
        <button type="button" onClick={onAction}>{action}</button>
      </section>
    </div>
  );
}
