import React, { useState } from "react";
import { Cpu } from "lucide-react";
import { useLightTheme } from "./ui.jsx";

/** Beyaz çizilmiş simgelerin açık temada görünen koyu eşi. */
const DARK_TWIN = { OpenAI: "openai", Grok: "grok", Kimi: "kimi" };

/**
 * Model adına göre yerel (/assets/models/*.png) resmi marka logosunu döndürür.
 * Görsel yüklenemezse temiz bir Lucide Cpu ikonu gösterir.
 */
function resolveBrandAsset(name = "") {
  const s = String(name || "").toLowerCase();
  if (s.includes("qwen")) return { src: "/assets/models/qwen.png", label: "Qwen" };
  if (s.includes("gemini")) return { src: "/assets/models/gemini.png", label: "Gemini" };
  if (s.includes("gemma")) return { src: "/assets/models/gemma.png", label: "Gemma" };
  if (s.includes("claude") || s.includes("anthropic")) return { src: "/assets/models/claude.png", label: "Claude" };
  if (s.includes("gpt") || s.includes("openai") || s.includes("chatgpt") || /\bo[134]\b/.test(s)) {
    return { src: "/assets/models/openai.png", label: "OpenAI" };
  }
  if (s.includes("deepseek")) return { src: "/assets/models/deepseek.png", label: "DeepSeek" };
  if (s.includes("llama") || s.includes("meta")) return { src: "/assets/models/meta.png", label: "Meta Llama" };
  if (s.includes("mistral") || s.includes("mixtral") || s.includes("codestral") || s.includes("devstral")) {
    return { src: "/assets/models/mistral.png", label: "Mistral" };
  }
  if (s.includes("grok") || s.includes("xai")) return { src: "/assets/models/grok.png", label: "Grok" };
  if (s.includes("kimi") || s.includes("moonshot")) return { src: "/assets/models/kimi.png", label: "Kimi" };
  if (s.includes("glm") || s.includes("zhipu") || s.includes("chatglm")) {
    return { src: "/assets/models/glm.png", label: "GLM" };
  }
  if (s.includes("hugging") || s.includes("hf")) {
    return { src: "/assets/models/huggingface.png", label: "HuggingFace" };
  }
  return null;
}

export default function ModelBrandIcon({ name = "", size = 16, className = "" }) {
  const [failedSrc, setFailedSrc] = useState("");
  const light = useLightTheme();
  const found = resolveBrandAsset(name);
  const brand = found && light && DARK_TWIN[found.label] ? { ...found, src: `/assets/models/${DARK_TWIN[found.label]}-acik.png` } : found;

  if (brand && failedSrc !== brand.src) {
    return (
      <img
        key={brand.src}
        src={brand.src}
        alt={brand.label}
        width={size}
        height={size}
        loading="lazy"
        decoding="async"
        onError={() => setFailedSrc(brand.src)}
        style={{ width: size, height: size }}
        className={`shrink-0 object-contain rounded-[4px] select-none ${className}`}
      />
    );
  }

  return (
    <Cpu
      style={{ width: size, height: size }}
      className={`text-[var(--text-secondary)] shrink-0 ${className}`}
    />
  );
}
