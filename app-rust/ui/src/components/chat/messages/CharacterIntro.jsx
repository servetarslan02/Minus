import React from "react";
import CharacterFace from "../../common/CharacterFace.jsx";

/** Karakterli sohbetin başı: karakterin adı ve açış sözü; boş sohbette karşılama ekranının yerine geçer. */
export default function CharacterIntro({ character, empty, children }) {
  if (!character) return children;
  const text = character.first_message?.trim();
  return (
    <>
      <div className={empty ? "my-auto w-full max-w-[560px] mx-auto flex flex-col items-center text-center" : "flex items-start gap-3"}>
        <CharacterFace character={character} size={empty ? 112 : 40} />
        <div className={empty ? "mt-4" : "min-w-0 flex-1"}>
          <div className={`font-semibold text-[var(--text-primary)] break-words ${empty ? "text-[24px] leading-tight tracking-[-0.02em]" : "text-[13.5px]"}`}>{character.name}</div>
          <div className={`whitespace-pre-wrap break-words leading-relaxed ${empty ? "mt-2.5 text-[15px] text-[var(--text-secondary)]" : "mt-1 text-[14px] text-[var(--text-primary)]"}`}>{text || (empty ? "İlk sözü sen söyle." : "")}</div>
        </div>
      </div>
      {!empty && children}
    </>
  );
}
