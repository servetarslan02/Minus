import React from "react";
import CharacterArt, { FACES } from "./characterArt.jsx";
import { faceOf, hueOf } from "../../utils/features/characters.js";

/** Karakterin yuvarlak resmi; çizimi yoksa adının baş harfi, adına göre değişmeyen bir renkle. */
export default function CharacterFace({ character, size = 46 }) {
  const name = character?.name || "";
  const face = faceOf(character);
  if (FACES.includes(face)) return <span className="face" style={{ "--s": `${size}px` }} aria-hidden="true"><CharacterArt face={face} /></span>;
  return <span className="face" style={{ "--h": hueOf(name), "--s": `${size}px` }} aria-hidden="true">{(name.trim()[0] || "?").toLocaleUpperCase("tr")}</span>;
}
