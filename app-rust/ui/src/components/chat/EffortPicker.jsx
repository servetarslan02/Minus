import React from "react";
import { RadioGroup } from "radix-ui";
import Pop from "../Popover.jsx";
import { EFFORTS, effortOf } from "../../utils/effort.js";

function Bars({ level }) {
  return (
    <span className="effort-bars" aria-hidden="true">
      {[1, 2, 3, 4].map((n) => <i key={n} data-on={level >= n || undefined} />)}
    </span>
  );
}

export default function EffortPicker({ value, onChange, streaming = false, qwen4 = false }) {
  const current = effortOf(value);
  return (
    <Pop
      label="Düşünme düzeyi"
      side="top"
      className="pop-effort"
      trigger={
        <button type="button" className="dock-btn" title={`Düşünme düzeyi: ${current.label}`} aria-label={`Düşünme düzeyi: ${current.label}`}>
          <Bars level={current.level} />
          <span className="hidden @lg:inline">{current.label}</span>
        </button>
      }
    >
      <h3 className="pop-title">Düşünme düzeyi</h3>
      <RadioGroup.Root value={current.id} onValueChange={onChange} aria-label="Düşünme düzeyi">
        {EFFORTS.map((e) => (
          <RadioGroup.Item key={e.id} value={e.id} className="pop-item">
            <Bars level={e.level} />
            <span className="pop-text">
              {e.label}
              <small>{qwen4 && e.id === "medium" ? "Bu modelde Yüksek ile aynı" : e.desc}</small>
            </span>
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
      {streaming && <p className="pop-note">Değişiklik sıradaki yanıtta geçerli olur.</p>}
    </Pop>
  );
}
