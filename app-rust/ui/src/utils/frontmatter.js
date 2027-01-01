/** SKILL.md'nin başındaki `---` bloğunu gövdeden ayırır; önizlemede yalnız gövde gösterilir. */
export function splitFrontmatter(text) {
  const m = /^\uFEFF?---\r?\n([\s\S]*?)\r?\n---\r?\n?/.exec(text || "");
  return m ? { head: m[1], body: text.slice(m[0].length).trimStart() } : { head: "", body: text || "" };
}
