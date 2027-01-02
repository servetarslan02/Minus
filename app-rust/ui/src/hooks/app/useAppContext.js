import { useMemo } from 'react';
import { useStableActions } from './useStableActions.js';

// Alt bileşenlerin okuduğu tek bağlam nesnesi: eylemler sabit kimliklidir, değer değişince nesne yenilenir.
export function useAppContext(actionMap, values) {
  const actions = useStableActions(actionMap);
  return useMemo(() => ({ ...actions, ...values }), [actions, ...Object.values(values)]);
}
