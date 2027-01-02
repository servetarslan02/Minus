import { useLayoutEffect, useRef, useState } from "react";

/**
 * Kimliği hiç değişmeyen, ama her çağrıldığında son çizimdeki işlevi çalıştıran eylemler döner.
 * Böylece ortak bağlam gereksiz yenilenmez ve hiçbir düğme eski durumla çalışmaz.
 */
export function useStableActions(actions) {
  const latestRef = useRef(actions);
  useLayoutEffect(() => {
    latestRef.current = actions;
  });
  const [stable] = useState(() =>
    Object.fromEntries(Object.keys(actions).map((name) => [name, (...args) => latestRef.current[name](...args)]))
  );
  return stable;
}
