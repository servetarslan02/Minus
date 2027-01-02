// Bir sohbetin sunucu adresi; yol biçimi yalnız burada yazılır.
export const sessionUrl = (id, path = "") => `/api/sessions/${encodeURIComponent(id)}${path}`;
