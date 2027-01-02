// Karakterlerin çizimleri. Hepsi 96×96 tuvalde, aynı yüz parçalarından kurulur; ayrı dosya inmez, temaya göre değişmez.
import React from "react";

const INK = "#26202b";

const Eyes = ({ y = 46, gap = 9, look = 0 }) => [48 - gap, 48 + gap].map((x) => (
  <g key={x}>
    <ellipse cx={x} cy={y} rx="3.4" ry="4.3" fill={INK} />
    <circle cx={x + 1.2 + look} cy={y - 1.5} r="1.3" fill="#fff" />
  </g>
));
/** Gülümserken kapanan göz. */
const HappyEyes = ({ y = 46, gap = 9 }) => <path d={`M${44 - gap} ${y + 1.5}q4 -5 8 0M${44 + gap} ${y + 1.5}q4 -5 8 0`} fill="none" stroke={INK} strokeWidth="2.6" strokeLinecap="round" />;
const Cheeks = ({ y = 53, color = "#ff8b7b" }) => <g fill={color} opacity="0.5"><ellipse cx="33.5" cy={y} rx="3.8" ry="2.6" /><ellipse cx="62.5" cy={y} rx="3.8" ry="2.6" /></g>;
const Smile = ({ y = 54, w = 6 }) => <path d={`M${48 - w} ${y}q${w} ${w * 0.75} ${w * 2} 0`} fill="none" stroke={INK} strokeWidth="2.5" strokeLinecap="round" />;
const Laugh = ({ y = 53 }) => (
  <g>
    <path d={`M41 ${y}h14q-.6 8.6 -7 8.6t-7 -8.6z`} fill="#7c2433" />
    <path d={`M42 ${y}h12l-.5 2.6h-11z`} fill="#fff" />
    <ellipse cx="48" cy={y + 7} rx="3.4" ry="1.7" fill="#f2798a" />
  </g>
);
const Nose = ({ color, y = 50 }) => <ellipse cx="48" cy={y} rx="2.7" ry="2.1" fill={color} />;
const Brows = ({ color, y = 38.5, tilt = 0, w = 2.6 }) => <path d={`M35 ${y + tilt}q4 -3 8 0M53 ${y}q4 -3 8 ${tilt}`} fill="none" stroke={color} strokeWidth={w} strokeLinecap="round" />;
const Head = ({ skin, shade }) => (
  <g>
    <path d="M40 60h16v13q-8 6 -16 0z" fill={shade} />
    <circle cx="27.5" cy="48" r="4.6" fill={shade} /><circle cx="68.5" cy="48" r="4.6" fill={shade} />
    <path d="M28 42q0 -19 20 -19t20 19v6q0 17 -20 17t-20 -17z" fill={skin} />
  </g>
);
const Body = ({ color, children }) => <g><path d="M14 98q1 -27 34 -27t34 27z" fill={color} />{children}</g>;
const Glasses = ({ color = INK, r = 7.4, y = 46, fill = "rgba(255,255,255,.28)" }) => (
  <g fill={fill} stroke={color} strokeWidth="2.2"><circle cx="38.5" cy={y} r={r} /><circle cx="57.5" cy={y} r={r} /><path d={`M46 ${y - 1}q2 -1.6 4 0`} fill="none" /></g>
);

const LIGHT = { skin: "#ffd9b8", shade: "#f2b98f", nose: "#f0a67f" };
const WARM = { skin: "#f1b98a", shade: "#da9a69", nose: "#d18a5b" };
const DEEP = { skin: "#a86a42", shade: "#8a5230", nose: "#8a5230" };

/** ad → [zemin rengi, çizim] */
const ART = {
  kod: ["#5b7cfa", () => (
    <>
      <Body color="#232a45"><path d="M36 72q12 12 24 0l3 5q-15 13 -30 0z" fill="#343e63" /><path d="M43 82v8M53 82v8" stroke="#9fb2ff" strokeWidth="2" strokeLinecap="round" /></Body>
      <Head {...LIGHT} />
      <path d="M26 42q-3 -24 22 -25q25 1 22 25q-4 -3 -5 -9q-9 3 -15 -3q-7 7 -18 4q-1 6 -6 8z" fill="#5a3524" />
      <path d="M26 45q-1 -30 22 -31t22 31" fill="none" stroke="#1b2036" strokeWidth="4.5" />
      <rect x="20.5" y="40" width="9.5" height="15" rx="4.7" fill="#33d9a0" /><rect x="66" y="40" width="9.5" height="15" rx="4.7" fill="#33d9a0" />
      <Eyes /><Glasses color="#2b3357" /><Nose color={LIGHT.nose} y={52.5} /><Cheeks y={56} /><Smile y={57} />
    </>
  )],
  dedektif: ["#e0a64a", () => (
    <>
      <Body color="#7b4b2a"><path d="M30 74l18 14l18 -14l6 6q-10 12 -24 12t-24 -12z" fill="#99623a" /><path d="M42 75l6 9l6 -9z" fill="#f4ead9" /></Body>
      <Head {...LIGHT} />
      <path d="M29 48l-1 -12h40l-1 12q-3 -5 -4 -10h-30q-1 5 -4 10z" fill="#3d2618" />
      <path d="M24 37q0 -24 24 -24t24 24q-24 -7 -48 0z" fill="#a6713f" /><path d="M36 15.500q-5 9 -4 19M60 15.500q5 9 4 19M48 13v20" stroke="#7d4f29" strokeWidth="1.8" fill="none" />
      <path d="M17 40q5 -7 17 -7h28q12 0 17 7q-15 -3 -31 -3t-31 3z" fill="#7d4f29" /><circle cx="48" cy="13.5" r="3.2" fill="#7d4f29" />
      <Brows color="#3d2618" y={42.5} tilt={-1} /><Eyes y={48} /><Nose color={LIGHT.nose} y={53} /><Smile y={57} w={5} />
      <circle cx="73" cy="67" r="10.5" fill="#d8f1ff" opacity=".85" /><circle cx="73" cy="67" r="10.5" fill="none" stroke="#3b3f4d" strokeWidth="3.6" /><path d="M66 75l-8 12" stroke="#3b3f4d" strokeWidth="5" strokeLinecap="round" /><path d="M67.5 63q2 -4 6 -4" stroke="#fff" strokeWidth="2.2" fill="none" strokeLinecap="round" />
    </>
  )],
  hoca: ["#3fa98c", () => (
    <>
      <Body color="#8d3f35"><path d="M39 72h18l-4 26h-10z" fill="#f0ddb4" /></Body>
      <Head {...WARM} />
      <path d="M27 50q-1 35 21 36t21 -36q-3 6 -9 6q-5 -5 -12 -1.500q-7 -3.5 -12 1.500q-6 0 -9 -6z" fill="#fbf8f2" /><path d="M36 74q4 5 6 9M58 74q-3 5 -5 9M48 73v11" stroke="#dcd5c8" strokeWidth="1.8" fill="none" strokeLinecap="round" />
      <path d="M20 31q-2 -24 28 -25q30 1 28 25q0 8 -28 8t-28 -8z" fill="#fffdf8" /><path d="M35 9q13 -6 26 0l-2 8q-11 -4 -22 0z" fill="#c8473d" />
      <path d="M21 27q26 -15 54 -2M22 34q26 -13 53 -4M31 13q20 1 39 13" stroke="#dfd6c4" strokeWidth="2.2" fill="none" strokeLinecap="round" />
      <HappyEyes y={45.5} /><path d="M34 41q4 -3.5 9 -.500M53 40.500q5 -3 9 .500" stroke="#fbf8f2" strokeWidth="3.2" strokeLinecap="round" fill="none" /><Nose color={WARM.nose} y={51} /><Cheeks y={52.5} color="#e8604f" />
      <path d="M36 56q6 -4 12 0q6 -4 12 0q-5 4 -12 1.500q-7 2.5 -12 -1.500z" fill="#efe9dd" /><path d="M43.5 60q4.5 4.5 9 0z" fill="#7c2433" />
    </>
  )],
  leonardo: ["#c9584a", () => (
    <>
      <Body color="#364f7d"><path d="M34 73q14 10 28 0l2 6q-16 10 -32 0z" fill="#e9dcc0" /></Body>
      <path d="M24 36q-7 22 2 38h44q9 -16 2 -38z" fill="#9a5b2c" />
      <Head {...LIGHT} />
      <path d="M29 51q0 29 19 32q19 -3 19 -32q-3 5 -8 5.500q-5 -3.5 -11 -1.500q-6 -2 -11 1.500q-5 -.500 -8 -5.500z" fill="#b26d38" /><path d="M42 72q2 4 3 7M54 72q-2 4 -3 7" stroke="#8f5226" strokeWidth="1.6" strokeLinecap="round" />
      <path d="M22 33q-3 -19 26 -20q31 -2 30 13q-1 8 -14 8q-18 -4 -42 -1z" fill="#2c2f48" /><path d="M29 26q12 -8 30 -7" stroke="#4a4f74" strokeWidth="2.4" fill="none" strokeLinecap="round" /><circle cx="55" cy="12.5" r="2.3" fill="#2c2f48" />
      <Brows color="#8f5226" y={40.5} /><Eyes y={46} /><Nose color={LIGHT.nose} y={51.5} /><path d="M42 59.500q6 5 12 0z" fill="#7c2433" />
      <path d="M78 93l-9 -27" stroke="#e5b667" strokeWidth="3.6" strokeLinecap="round" /><path d="M67 67l4.5 -1.600q1 -8 -5.5 -11.400q-3 7 1 13z" fill="#ffd34d" />
    </>
  )],
  ogretmen: ["#f08a5d", () => (
    <>
      <Body color="#2f8f83"><path d="M38 72l10 10l10 -10l4 4l-14 14l-14 -14z" fill="#fff" /></Body>
      <circle cx="48" cy="14" r="9" fill="#6b3a26" /><path d="M24 50q-5 -34 24 -34t24 34q-2 8 -6 10v-20h-36v20q-4 -2 -6 -10z" fill="#6b3a26" />
      <Head {...LIGHT} />
      <path d="M28 43q-2 -21 20 -21t20 21q-9 -2 -13 -11q-8 10 -27 11z" fill="#7f4730" />
      <Eyes /><Glasses color="#c0392b" r={7.8} /><Nose color={LIGHT.nose} y={52.5} /><Cheeks y={56} /><Laugh y={55.5} />
      <path d="M55 8l14 12" stroke="#ffd34d" strokeWidth="4" strokeLinecap="round" /><path d="M69 20l3.6 3l-1 -4.600z" fill={INK} />
    </>
  )],
  profesor: ["#8f6ad9", () => (
    <>
      <Body color="#f5f7fb"><path d="M38 72l10 12l10 -12l5 26h-30z" fill="#dfe5ef" /><path d="M44 79h8l2 15l-6 4l-6 -4z" fill="#e2554d" /></Body>
      <path d="M26 54q-12 -1 -9 -10q-8 -8 2 -13q-3 -11 10 -11q5 -10 19 -8q14 -2 19 8q13 0 10 11q10 5 2 13q3 9 -9 10z" fill="#eef0f5" /><path d="M21 42q5 2 7 -2M75 42q-5 2 -7 -2M30 22q4 1 5 5M66 22q-4 1 -5 5" stroke="#cdd2de" strokeWidth="2" fill="none" strokeLinecap="round" />
      <Head {...LIGHT} />
      <path d="M29 37q6 -12 19 -12t19 12q-8 -6 -19 -6t-19 6z" fill="#eef0f5" />
      <Brows color="#cdd2de" y={39} tilt={-1.5} w={4} /><Eyes y={47} /><Nose color={LIGHT.nose} y={52} /><Cheeks y={54} />
      <path d="M35.5 58q5 -6 12.5 -2.500q7.5 -3.5 12.5 2.500q-7 3.5 -12.5 1q-5.5 2.5 -12.5 -1z" fill="#e3e6ee" /><path d="M43.5 61q4.5 4 9 0z" fill="#7c2433" />
    </>
  )],
  masalci: ["#4a3fa0", () => (
    <>
      <circle cx="15" cy="30" r="1.6" fill="#ffe28a" /><circle cx="82" cy="24" r="2" fill="#ffe28a" /><circle cx="77" cy="44" r="1.3" fill="#fff" /><circle cx="17" cy="52" r="1.4" fill="#fff" />
      <Body color="#6f4fd0"><path d="M30 92l2 -5l2 5l-5 -3h6zM62 86l2 -5l2 5l-5 -3h6z" fill="#ffe28a" /></Body>
      <Head {...LIGHT} />
      <path d="M28 51q-2 37 20 42q22 -5 20 -42q-4 7 -9 7q-5 -4 -11 -2q-6 -2 -11 2q-5 0 -9 -7z" fill="#f3f1fb" /><path d="M41 75q2 6 4 9M55 75q-2 6 -4 9" stroke="#d3cdea" strokeWidth="1.8" strokeLinecap="round" />
      <path d="M27 36q10 -32 30 -34q-3 6 2 11q7 9 10 23z" fill="#8a66ee" /><path d="M18 39q0 -6 30 -7t30 7q0 4 -30 3.500t-30 -3.500z" fill="#7450dc" /><path d="M44 16l1.7 3.500l3.8 .5l-2.8 2.700l.7 3.800l-3.4 -1.800l-3.4 1.800l.7 -3.800l-2.8 -2.700l3.8 -.5z" fill="#ffe28a" />
      <Eyes y={48} /><Nose color={LIGHT.nose} y={53.5} /><Cheeks y={55} /><path d="M37 59q5 -4 11 -1q6 -3 11 1q-6 3 -11 1q-5 2 -11 -1z" fill="#e4dff5" /><path d="M43.5 62q4.5 4 9 0z" fill="#7c2433" />
    </>
  )],
  papagan: ["#36b5d8", () => (
    <>
      <path d="M17 98q-2 -34 13 -46h36q15 12 13 46z" fill="#e8463f" /><path d="M17 98q0 -22 9 -32q9 10 6 32z" fill="#2f6fe0" /><path d="M79 98q0 -22 -9 -32q-9 10 -6 32z" fill="#2f6fe0" /><path d="M21 84q5 -4 10 0M65 84q5 -4 10 0" stroke="#ffd34d" strokeWidth="3.4" fill="none" />
      <path d="M43 17q-5 -11 2 -14q1 6 4 9q1 -8 8 -8q-2 7 -2 13z" fill="#ffd34d" />
      <path d="M21 46q0 -32 27 -32t27 32q0 26 -27 26t-27 -26z" fill="#f2564c" />
      <ellipse cx="35" cy="44" rx="11.5" ry="13" fill="#fff" /><ellipse cx="61" cy="44" rx="11.5" ry="13" fill="#fff" />
      <circle cx="37" cy="43" r="5" fill={INK} /><circle cx="59" cy="43" r="5" fill={INK} /><circle cx="38.8" cy="41" r="1.7" fill="#fff" /><circle cx="60.8" cy="41" r="1.7" fill="#fff" />
      <path d="M38 50q10 -11 20 0q1 12 -10 17q-11 -5 -10 -17z" fill="#ffc23d" /><path d="M39 54q9 4 18 0" stroke="#d98d16" strokeWidth="2" fill="none" strokeLinecap="round" /><circle cx="44.5" cy="49.5" r="1" fill="#a8680c" /><circle cx="51.5" cy="49.5" r="1" fill="#a8680c" />
      <rect x="64" y="66" width="25" height="17" rx="8" fill="#fff" /><path d="M71 81l-2 7l8 -6z" fill="#fff" /><text x="76.5" y="78.5" textAnchor="middle" fontSize="10.5" fontWeight="800" fill="#2f6fe0" fontFamily="Inter, sans-serif">Aa</text>
    </>
  )],
  kedi: ["#d9698f", () => (
    <>
      <path d="M21 98q0 -28 27 -28t27 28z" fill="#32343f" /><path d="M39 72l9 6l9 -6l1 10l-10 -3.500l-10 3.500z" fill="#ffd34d" /><circle cx="48" cy="78" r="2.6" fill="#e0a21f" />
      <path d="M22 44l-2 -30q12 3 19 12zM74 44l2 -30q-12 3 -19 12z" fill="#3b3d4a" /><path d="M25.5 33l-1 -12q6 2 10 7zM70.5 33l1 -12q-6 2 -10 7z" fill="#f4a3b8" />
      <path d="M19 48q0 -26 29 -26t29 26q0 25 -29 25t-29 -25z" fill="#454856" /><path d="M31 58q0 -9 17 -9t17 9q0 13 -17 13t-17 -13z" fill="#f2f1ee" />
      <ellipse cx="35" cy="45" rx="6.4" ry="7" fill="#b9ee6c" /><ellipse cx="61" cy="45" rx="6.4" ry="7" fill="#b9ee6c" /><ellipse cx="35.5" cy="45" rx="2.5" ry="5.6" fill={INK} /><ellipse cx="60.5" cy="45" rx="2.5" ry="5.6" fill={INK} /><circle cx="36.8" cy="42" r="1.3" fill="#fff" /><circle cx="61.8" cy="42" r="1.3" fill="#fff" />
      <circle cx="61" cy="45" r="9.4" fill="rgba(255,255,255,.14)" stroke="#ffd34d" strokeWidth="2.4" /><path d="M69.5 49q5 9 2 20" stroke="#ffd34d" strokeWidth="1.5" fill="none" />
      <path d="M28 35.500l10 1.500M56 33l10 -3" stroke="#272935" strokeWidth="2.8" strokeLinecap="round" />
      <path d="M45 54h6l-3 3.600z" fill="#e5738f" /><path d="M48 57.500v2.500q-3 4.5 -7 2M48 60q3 4.5 8 .500" stroke={INK} strokeWidth="2" fill="none" strokeLinecap="round" /><path d="M14 53l13 2M14 61l13 -2M82 53l-13 2M82 61l-13 -2" stroke="#8b8e9d" strokeWidth="1.4" strokeLinecap="round" />
    </>
  )],
  robot: ["#22b88f", () => (
    <>
      <path d="M17 98q0 -22 15 -22h32q15 0 15 22z" fill="#dbe4ee" /><rect x="37" y="82" width="22" height="13" rx="4" fill="#26304a" /><path d="M41 88.500h4l2 -4l3 7l2 -3h3" stroke="#35e0ad" strokeWidth="1.8" fill="none" strokeLinejoin="round" strokeLinecap="round" /><rect x="41" y="68" width="14" height="9" fill="#9fb0c3" />
      <path d="M48 20v-9" stroke="#9fb0c3" strokeWidth="3.6" /><circle cx="48" cy="9" r="4.6" fill="#ffb13d" /><circle cx="46.6" cy="7.6" r="1.4" fill="#ffe3ae" />
      <rect x="13" y="36" width="9" height="19" rx="4.5" fill="#9fb0c3" /><rect x="74" y="36" width="9" height="19" rx="4.5" fill="#9fb0c3" />
      <rect x="19" y="19" width="58" height="51" rx="17" fill="#f3f7fb" /><path d="M24 60q5 10 24 10t24 -10q-2 10 -12 10h-24q-10 0 -12 -10z" fill="#d3deea" />
      <rect x="26" y="28" width="44" height="32" rx="11" fill="#1f2841" />
      <path d="M34.5 44q4 -6.5 8 0M53.5 44q4 -6.5 8 0" stroke="#35e0ad" strokeWidth="3.6" fill="none" strokeLinecap="round" /><path d="M42 50.500q6 5.5 12 0" stroke="#35e0ad" strokeWidth="3" fill="none" strokeLinecap="round" /><path d="M32 33q5 -2 11 -2" stroke="#4b5a86" strokeWidth="2" strokeLinecap="round" />
    </>
  )],
  kasif: ["#253a72", () => (
    <>
      <circle cx="13" cy="20" r="1.7" fill="#fff" /><circle cx="83" cy="17" r="2.2" fill="#ffe28a" /><circle cx="85" cy="52" r="1.4" fill="#fff" /><circle cx="10" cy="57" r="1.5" fill="#ffe28a" /><path d="M70 7q7 1 9 8q-7 -1 -9 -8z" fill="#ff8b5e" />
      <path d="M13 98q0 -25 35 -25t35 25z" fill="#eef2f8" /><rect x="37" y="81" width="22" height="12" rx="4" fill="#ff8b5e" /><circle cx="43" cy="87" r="2" fill="#fff" /><circle cx="53" cy="87" r="2" fill="#ffe28a" />
      <circle cx="48" cy="44" r="33" fill="#eef2f8" /><path d="M15.5 50q2 27 32.5 27t32.5 -27q-4 19 -32.5 19t-32.5 -19z" fill="#cdd7e6" />
      <circle cx="48" cy="44" r="26" fill="#3b4f8c" />
      <path d="M28 44q0 -19 20 -19t20 19v4q0 17 -20 17t-20 -17z" fill={DEEP.skin} /><path d="M27 41q1 -18 21 -18t21 18q-5 -1 -7 -5q-3 3 -7 0q-4 4 -8 0q-4 4 -8 0q-4 5 -12 5z" fill="#241820" />
      <Eyes y={46.5} /><Nose color={DEEP.nose} y={51.5} /><Cheeks y={54} color="#e2604f" /><Laugh y={54.5} />
      <path d="M27 33q5 -9 14 -12" stroke="#fff" strokeWidth="3.6" fill="none" strokeLinecap="round" opacity=".75" />
    </>
  )],
  koc: ["#f6b32f", () => (
    <>
      <Body color="#e2423f"><path d="M26 76l-4 22M70 76l4 22" stroke="#fff" strokeWidth="3.6" /><path d="M39 73q9 8 18 0" stroke="#fff" strokeWidth="3" fill="none" /></Body>
      <Head {...DEEP} />
      <path d="M27 40q-4 -24 21 -24t21 24q-4 -5 -5 -8h-32q-1 3 -5 8z" fill="#2a1b18" />
      <path d="M26 37q22 -8 44 0v-7q-22 -8 -44 0z" fill="#fff" /><path d="M26.5 34q21.5 -8 43 0" stroke="#e2423f" strokeWidth="2.4" fill="none" />
      <Brows color="#2a1b18" y={41.5} w={3} /><Eyes y={47.5} /><Nose color="#7a4526" y={52.5} /><Laugh y={55} />
      <path d="M38 73q5 11 10 12q5 -1 10 -12" stroke="#1f2a44" strokeWidth="2" fill="none" /><path d="M43 84h11l5 3l-5 3h-3a4.5 4.5 0 1 1 -8 -2z" fill="#3ed0a0" /><circle cx="46.5" cy="88.5" r="1.8" fill="#1f2a44" />
    </>
  )],
  ninja: ["#e85d4c", () => (
    <>
      <path d="M71 31q12 -7 17 -1q-5 2 -8 6q7 1 7 8q-9 1 -16 -7z" fill="#35d6a5" />
      <Body color="#262a3b"><path d="M35 73l26 20M61 73l-26 20" stroke="#3a4059" strokeWidth="4.5" /></Body>
      <path d="M24 45q0 -28 24 -28t24 28q0 26 -24 26t-24 -26z" fill="#2d3247" />
      <path d="M28 41q20 -5 40 0v9q-20 6 -40 0z" fill={LIGHT.skin} /><path d="M25 38q23 -9 46 0v-7.500q-23 -8 -46 0z" fill="#35d6a5" /><rect x="40" y="26.5" width="16" height="8.6" rx="2.5" fill="#dfe6ef" /><path d="M45 31h6M48 28.500v5" stroke="#7d8aa0" strokeWidth="1.7" strokeLinecap="round" />
      <Eyes y={45.5} /><path d="M33 40.500l9 1.700M63 40.500l-9 1.7" stroke={INK} strokeWidth="2.6" strokeLinecap="round" /><path d="M34 59q14 7 28 0" stroke="#3f4661" strokeWidth="2.2" fill="none" strokeLinecap="round" />
    </>
  )],
  korsan: ["#3a9bdc", () => (
    <>
      <Body color="#f4f6fa"><path d="M19 88q29 9 58 0M25 79q23 8 46 0" stroke="#d6413c" strokeWidth="4.6" fill="none" /></Body>
      <Head {...WARM} />
      <path d="M28 53q1 21 20 23q19 -2 20 -23q-4 6 -10 5.500q-5 -3 -10 -1q-5 -2 -10 1q-6 .5 -10 -5.500z" fill="#b5481f" />
      <path d="M25 37q0 -22 23 -22t23 22z" fill="#232536" /><path d="M15 37q8 -14 33 -14t33 14q-3 5 -9 2q-24 -8 -48 0q-6 3 -9 -2z" fill="#2e3148" /><path d="M16 36.500q9 -12 32 -12t32 12" stroke="#ffd34d" strokeWidth="2" fill="none" />
      <circle cx="48" cy="29" r="4.4" fill="#fff" /><circle cx="46.4" cy="28.6" r="1.1" fill={INK} /><circle cx="49.6" cy="28.6" r="1.1" fill={INK} /><path d="M46.5 32.500h3" stroke="#fff" strokeWidth="3" />
      <path d="M29 42l38 5" stroke="#232536" strokeWidth="2.2" /><path d="M50.5 42.500h13q0 11 -6.5 11t-6.5 -11z" fill="#232536" />
      <ellipse cx="39" cy="48" rx="3.4" ry="4.3" fill={INK} /><circle cx="40.2" cy="46.5" r="1.3" fill="#fff" /><Nose color={WARM.nose} y={53} /><path d="M37 59q5 -4 11 -1q6 -3 11 1q-5 3.5 -11 1.500q-6 2 -11 -1.500z" fill="#96380f" /><path d="M43 62.500h10q-.5 5.5 -5 5.500t-5 -5.500z" fill="#7c2433" /><rect x="44" y="62.5" width="3.5" height="2.4" fill="#ffd34d" /><rect x="47.5" y="62.5" width="4.5" height="2.4" fill="#fff" />
      <circle cx="27" cy="55" r="3" fill="none" stroke="#ffd34d" strokeWidth="2" />
    </>
  )],
};

export const FACES = Object.keys(ART);

export default function CharacterArt({ face }) {
  const [bg, Drawing] = ART[face];
  return (
    <svg viewBox="0 0 96 96" aria-hidden="true" focusable="false">
      <rect width="96" height="96" fill={bg} />
      <circle cx="48" cy="50" r="40" fill="#fff" opacity="0.13" />
      <Drawing />
    </svg>
  );
}
