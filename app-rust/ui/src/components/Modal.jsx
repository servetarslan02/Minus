import React from "react";
import { Dialog } from "radix-ui";

/**
 * Bütün pencerelerin ortak çerçevesi. Odak içeride kalır, Esc kapatır, kapanınca odak geldiği yere döner.
 * Bildirimler pencerenin dışındadır ama tıklanınca pencereyi kapatmaz.
 */
export default function Modal({ open, onClose, label, className = "", children, testId, role, place = "center", ...content }) {
  return (
    <Dialog.Root open={open} onOpenChange={(next) => !next && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className="modal-veil" data-place={place}>
          <Dialog.Content
            role={role}
            aria-describedby={undefined}
            data-testid={testId}
            className={`modal-box ${className}`}
            onPointerDownOutside={(e) => e.target.closest?.("[data-over-modal]") && e.preventDefault()}
            {...content}
          >
            <Dialog.Title className="sr-only">{label}</Dialog.Title>
            {children}
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
