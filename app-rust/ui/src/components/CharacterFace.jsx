import React from "react";
import { hueOf } from "../utils/characters.js";

/** Karakterin baş harfli yuvarlağı; rengi adına göre değişmez. */
export default function CharacterFace({ name = "", size = 46 }) {
  return <span className="face" style={{ "--h": hueOf(name), "--s": `${size}px` }} aria-hidden="true">{(name.trim()[0] || "?").toLocaleUpperCase("tr")}</span>;
}
