import { themes } from "prism-react-renderer";
import "./prismGrammars.js";

const EXT_TO_PRISM_LANG = {
  js: "javascript", mjs: "javascript", cjs: "javascript",
  jsx: "jsx", ts: "typescript", tsx: "tsx",
  py: "python", pyw: "python",
  rs: "rust", go: "go", java: "java", kt: "kotlin", kts: "kotlin", swift: "swift",
  c: "c", h: "c", cpp: "cpp", cc: "cpp", cxx: "cpp", hpp: "cpp", hh: "cpp",
  cs: "csharp", php: "php", rb: "ruby", lua: "lua",
  css: "css", scss: "scss", sass: "sass", less: "less",
  html: "markup", htm: "markup", xml: "markup", svg: "markup", vue: "markup",
  json: "json", jsonc: "json", yaml: "yaml", yml: "yaml", toml: "toml", ini: "ini",
  md: "markdown", mdx: "markdown", sql: "sql", graphql: "graphql", gql: "graphql",
  sh: "bash", bash: "bash", zsh: "bash", ps1: "powershell", psm1: "powershell",
  bat: "batch", cmd: "batch", dockerfile: "docker", makefile: "makefile",
  mermaid: "markdown",
};

export function detectPrismLang(filePathOrLang) {
  if (!filePathOrLang || typeof filePathOrLang !== "string") return "clike";
  const raw = filePathOrLang.trim().toLowerCase();
  if (EXT_TO_PRISM_LANG[raw]) return EXT_TO_PRISM_LANG[raw];
  const base = raw.split(/[\\/]/).pop() || "";
  if (base === "dockerfile") return "docker";
  if (base === "makefile") return "makefile";
  const dot = base.lastIndexOf(".");
  if (dot < 0) return "clike";
  const ext = base.slice(dot + 1);
  return EXT_TO_PRISM_LANG[ext] || "clike";
}

export function getVsCodeChrome(theme) {
  const isLight = theme === "light";
  return {
    isLight,
    prismTheme: isLight ? themes.vsLight : themes.vsDark,
    boxCls: isLight
      ? "rounded-xl border border-[#d4d4d4] bg-[#ffffff] overflow-hidden shadow-sm"
      : "rounded-xl border border-[#333333] bg-[#1e1e1e] overflow-hidden shadow-sm",
    headerCls: isLight
      ? "px-3 py-1.5 border-b border-[#e5e5e5] bg-[#f3f3f3] flex items-center justify-between gap-2 text-[11px] font-mono text-[#333333]"
      : "px-3 py-1.5 border-b border-[#2d2d2d] bg-[#252526] flex items-center justify-between gap-2 text-[11px] font-mono text-[#cccccc]",
    gutterCls: isLight
      ? "w-10 pr-2.5 mr-2.5 text-right select-none text-[#237893] border-r border-[#e5e5e5] shrink-0 tabular"
      : "w-10 pr-2.5 mr-2.5 text-right select-none text-[#858585] border-r border-[#2d2d2d] shrink-0 tabular",
    rowHoverCls: isLight ? "hover:bg-[#f0f0f0]/70" : "hover:bg-[#2a2d2e]/70",
    mutedCls: isLight ? "text-[#6e6e6e]" : "text-[#858585]",
    bodyTextCls: isLight ? "text-[#1e1e1e]" : "text-[#d4d4d4]",
    bodyBgCls: isLight ? "bg-[#ffffff]" : "bg-[#1e1e1e]",
  };
}

export function classifyTerminalLine(line, isLight) {
  // "0 failed", "0 errors" iyi haberdir; hata rengi almaz.
  const s = String(line || "").replace(/\b(0|no|sıfır)\s+(errors?|failed|failures?|warnings?|hata|uyarı)\b/gi, "");
  if (/\b(error|err|fatal|panic|failed|exception|traceback|hata)\b|^\s*✗|^\s*✖/i.test(s)) {
    return isLight ? "text-[#c72e0f]" : "text-[#f48771]";
  }
  if (/\b(warn|warning|deprecated|uyarı)\b|^\s*⚠/i.test(s)) {
    return isLight ? "text-[#946600]" : "text-[#cca700]";
  }
  if (/\b(ok|pass|passed|success|built|finished|done|tamamlandı|başarılı)\b|^\s*✓|^\s*✔/i.test(s)) {
    return isLight ? "text-[#16825d]" : "text-[#89d185]";
  }
  if (/^\s*(\$|PS\s+[^>]+>|>\s|Compiling|Building|Running|Finished|Testing)/i.test(s)) {
    return isLight ? "text-[#0070c1]" : "text-[#4ec9b0]";
  }
  return isLight ? "text-[#1e1e1e]" : "text-[#d4d4d4]";
}

export function detectGenericOutputKind(toolName, text) {
  const name = String(toolName || "").toLowerCase();
  if (
    name.includes("tree") ||
    name.includes("list_dir")
  ) {
    return "tree";
  }
  if (
    name.includes("grep") ||
    name.includes("search_file")
  ) {
    return "search";
  }
  const trimmed = String(text || "").trim();
  if (
    trimmed.length > 1 &&
    trimmed.length <= 60000 &&
    ((trimmed.startsWith("{") && trimmed.endsWith("}")) ||
      (trimmed.startsWith("[") && trimmed.endsWith("]")))
  ) {
    try {
      JSON.parse(trimmed);
      return "json";
    } catch {}
  }
  return "plain";
}

export function parseSearchLine(line) {
  if (typeof line !== "string") return null;
  // Dosya başlığı altında gruplu biçim: "12: eşleşme", "13- çevre satırı"
  const grouped = line.match(/^(\d+)([:-]) (.*)$/);
  if (grouped) return { file: "", lineNum: grouped[1], content: grouped[3], isMatch: grouped[2] === ":" };
  // Kayıtlı eski sohbetlerdeki "dosya:satır: metin" biçimi
  const m = line.match(/^((?:[a-zA-Z]:)?[^:\n]+):(\d+)(?::\d+)?:\s?(.*)$/);
  if (!m) return null;
  return { file: m[1], lineNum: m[2], content: m[3], isMatch: true };
}

export function parseDirListLine(line) {
  if (typeof line !== "string") return null;
  const m = line.match(/^(dir|file)\t(.+?)\t(\d+)$/i);
  if (!m) return null;
  return {
    isFolder: m[1].toLowerCase() === "dir",
    name: m[2],
    sizeBytes: Number(m[3]),
  };
}

