export function resolveConfirmEnterTarget(activeEl, cancelEl, secondaryEl) {
  if (cancelEl && activeEl === cancelEl) return false;
  if (secondaryEl && activeEl === secondaryEl) return "secondary";
  return true;
}
