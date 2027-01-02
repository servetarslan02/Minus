/** Düşünme düzeyleri. `level` düğmedeki çubuk sayısıdır. */
export const EFFORTS = [
  { id: "off", label: "Kapalı", level: 0, desc: "Doğrudan yanıtlar, en hızlısı" },
  { id: "auto", label: "Otomatik", level: 2, desc: "Soruya göre kendisi ayarlar" },
  { id: "low", label: "Düşük", level: 1, desc: "Kısa düşünür" },
  { id: "medium", label: "Orta", level: 2, desc: "Günlük işler için" },
  { id: "high", label: "Yüksek", level: 3, desc: "Kod ve çok adımlı işler için" },
  { id: "xhigh", label: "Çok yüksek", level: 4, desc: "En zor işler, en yavaşı" },
];
const SAME = { none: "off", max: "xhigh" };
export const effortOf = (value) => EFFORTS.find((e) => e.id === (SAME[value] || value)) || EFFORTS[3];
