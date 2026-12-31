let confirmHandler = null;

/**
 * Uygulama kökünden (App.jsx) mevcut temalı onay/giriş modalını (askConfirm) bağlar.
 */
export function registerConfirmHandler(fn) {
  confirmHandler = typeof fn === "function" ? fn : null;
}

/**
 * Tarayıcının ham window.confirm kutusu yerine Minus'un kendi temalı onay modalını açar.
 */
export async function confirmAction({
  title = "Onay",
  description = "",
  confirmText = "Onayla",
  tone = "danger",
} = {}) {
  if (confirmHandler) {
    return Boolean(
      await confirmHandler({
        title,
        description,
        confirmText,
        tone,
      })
    );
  }
  if (typeof window !== "undefined" && typeof window.confirm === "function") {
    return window.confirm(description || title);
  }
  return false;
}

/**
 * Tarayıcının ham window.prompt kutusu yerine Minus'un kendi temalı giriş modalını açar.
 */
export async function promptAction({
  title = "Giriş Gerekli",
  description = "",
  placeholder = "",
  defaultValue = "",
  confirmText = "Gönder",
  inputType = "password",
} = {}) {
  if (confirmHandler) {
    const res = await confirmHandler({
      title,
      description,
      confirmText,
      tone: "default",
      input: true,
      placeholder,
      defaultValue,
      inputType,
    });
    return typeof res === "string" ? res : null;
  }
  if (typeof window !== "undefined" && typeof window.prompt === "function") {
    return window.prompt(description || title, defaultValue);
  }
  return null;
}
