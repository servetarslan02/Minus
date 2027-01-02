import React from "react";

// Değişikliğin türü her yerde aynı işaret ve renkle: yeni yeşil, değişen kehribar, silinen kırmızı, adı değişen mavi.
const KINDS = {
  created: ["+", "Yeni dosya", "var(--diff-add-text)"],
  modified: ["•", "Değişti", "var(--warning)"],
  deleted: ["−", "Silindi", "var(--diff-del-text)"],
  renamed: ["→", "Adı değişti", "var(--info)"],
};

export default function FileChangeMark({ file, className = "" }) {
  const [sign, label, color] = KINDS[file?.kind] || KINDS.modified;
  const text = file?.from ? `${label}: ${file.from}` : label;
  return (
    <span role="img" aria-label={text} title={text} style={{ color }} className={`inline-flex w-4 h-4 items-center justify-center shrink-0 font-mono text-[14px] leading-none font-semibold ${className}`}>
      {sign}
    </span>
  );
}
