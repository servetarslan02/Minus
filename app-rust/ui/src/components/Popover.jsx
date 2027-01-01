import React from "react";
import { Popover } from "radix-ui";

/**
 * Düğmeye bağlı küçük pencere. Dışına tıklayınca ve Esc ile kapanır, kapanınca odak düğmeye döner, ekrana sığar.
 * `trigger` düğmenin kendisidir; `children` işlevse `close` alır.
 */
export default function Pop({ trigger, label, side = "bottom", align = "end", className = "", testId, onOpen, children }) {
  const [open, setOpen] = React.useState(false);
  const change = (next) => {
    setOpen(next);
    if (next) onOpen?.();
  };
  return (
    <Popover.Root open={open} onOpenChange={change}>
      <Popover.Trigger asChild>{trigger}</Popover.Trigger>
      <Popover.Portal>
        <Popover.Content side={side} align={align} sideOffset={8} collisionPadding={10} aria-label={label} data-testid={testId} className={`pop ${className}`}>
          {typeof children === "function" ? children(() => setOpen(false)) : children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
