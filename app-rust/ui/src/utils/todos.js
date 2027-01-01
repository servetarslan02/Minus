const DONE = new Set(["bitti", "tamamlandi", "tamamlandı", "completed", "done"]);

export const isTodoDone = (item) => DONE.has(String(item?.durum ?? item?.status ?? "").trim().toLowerCase()) || Boolean(item?.done);

export const todoText = (item) => item?.aciklama || item?.title || item?.text || (typeof item === "string" ? item : "(Başlıksız iş)");
