// Sohbetteki araç satırları: hangi araç ne yapıyor, hangileri tek satırda birleşir. Çizim ToolActivity.jsx'tedir.
import { TOOL } from "./toolNames.js";
import { parsePartialJsonFields } from "./chatHelpers.js";
import { baseName, pathKey } from "../files/fileChanges.js";
import { screenAction } from "../app/screenActions.js";

// araç: [simge, sürerken, bitince, birleşince ("3 dosya okundu" gibi)]
const TOOLS = {
  read_file: ["read", "Okunuyor", "Okundu", "dosya okundu"],
  list_directory: ["folder", "Klasöre bakılıyor", "Klasöre bakıldı", "klasöre bakıldı"],
  directory_tree: ["folder", "Klasöre bakılıyor", "Klasöre bakıldı", "klasöre bakıldı"],
  search_files: ["search", "Dosyalarda aranıyor", "Dosyalarda arandı", "arama yapıldı"],
  find_files: ["search", "Dosya aranıyor", "Dosya arandı", "arama yapıldı"],
  edit_file: ["edit", "Düzenleniyor", "Düzenlendi", "düzenleme"],
  write_file: ["write", "Yazılıyor", "Yazıldı", "kez yazıldı"],
  powershell: ["shell", "Komut çalışıyor", "Çalıştırıldı", "kez çalıştırıldı"],
  run_background_job: ["job", "Arka planda çalışıyor", "Arka planda çalıştı", "kez çalıştı"],
  view_background_job: ["job", "İşin çıktısına bakılıyor", "İşin çıktısına bakıldı", "kez işe bakıldı"],
  list_background_jobs: ["job", "Arka plan işlerine bakılıyor", "Arka plan işlerine bakıldı", "kez işlere bakıldı"],
  stop_background_job: ["job", "İş durduruluyor", "İş durduruldu", "iş durduruldu"],
  spawn_subagent: ["agent", "Yardımcı çalışıyor", "Yardımcı bitirdi", "yardımcı çalıştı"],
  schedule_task: ["plan", "Zamanlayıcı ayarlanıyor", "Zamanlayıcı ayarlandı", "zamanlama"],
  web_search: ["web", "Web'de aranıyor", "Web'de arandı", "web araması"],
  web_fetch_content: ["web", "Sayfa okunuyor", "Sayfa okundu", "sayfa okundu"],
  browser_control: ["web", "Tarayıcıda", "Tarayıcıda", "tarayıcı adımı"],
  desktop_control: ["desktop", "Masaüstünde", "Masaüstünde", "masaüstü adımı"],
  rag_search: ["search", "Belgelerde aranıyor", "Belgelerde arandı", "belge araması"],
  memory_search: ["memory", "Hafızaya bakılıyor", "Hafızaya bakıldı", "hafıza araması"],
  memory_add: ["memory", "Hafızaya yazılıyor", "Hafızaya yazıldı", "hafıza kaydı"],
  manage_todos: ["plan", "Plan güncelleniyor", "Plan güncellendi", "kez plan güncellendi"],
  read_skill: ["skill", "Beceri okunuyor", "Beceri okundu", "beceri okundu"],
  find_tool: ["search", "Araç aranıyor", "Araç arandı", "araç araması"],
};

const FAILED = { read_file: "Okunamadı", edit_file: "Düzenlenemedi", write_file: "Yazılamadı", web_fetch_content: "Sayfa okunamadı" };

const oneLine = (v) => String(v ?? "").replace(/\s+/g, " ").trim();
const argsCache = new WeakMap();

/** Aracın adı ve parametreleri; `call_expert_tool` içindeki asıl araç açılır. */
export function toolCall(block) {
  const hit = argsCache.get(block);
  if (hit) return hit;
  let name = String(block?.name || "").trim().replace(/^core\./, "");
  let args = parsePartialJsonFields(block?.args) || {};
  if (name === TOOL.CALL_EXPERT_TOOL && typeof args.tool === "string") {
    name = args.tool.replace(/^core\./, "");
    const inner = args.args ?? args.arguments;
    args = (inner && typeof inner === "object" ? inner : parsePartialJsonFields(inner)) || {};
  }
  const call = { name, args };
  if (block && typeof block === "object") argsCache.set(block, call);
  return call;
}

/** Satırın söylediği: simge, iş (yapılıyor / yapıldı) ve neye yapıldığı. */
export function describeTool(block, running = !block?.done) {
  const { name, args } = toolCall(block);
  const screen = screenAction(name, args, block?.result);
  const known = screen?.verbs ? [TOOLS[name][0], ...screen.verbs, TOOLS[name][3]] : TOOLS[name];
  const path = args.path || args.file_path || args.dosya || "";
  const command = args.command || args.cmd || "";
  let target = "";
  if (command) target = oneLine(command);
  else if (screen) target = oneLine(screen.target);
  else if (/^(search_files|find_files)$/.test(name)) target = oneLine(args.query || args.pattern || args.name);
  else if (path) target = name === TOOL.LIST_DIRECTORY ? oneLine(path) : baseName(path);
  else target = oneLine(args.url || args.query || args.job_id || args.task || args.prompt || args.name || args.title || args.text || args.content || "");
  if (known?.[0] === "folder" && /^\.?[\\/]?$/.test(target)) target = "çalışma klasörü";
  return {
    name,
    icon: known?.[0] || "tool",
    verb: !running && block?.isError && FAILED[name] ? FAILED[name] : known ? known[running ? 1 : 2] : oneLine(name.replace(/^mcp__/, "").replace(/_+/g, " ")) || "Araç",
    target: target.slice(0, 240),
    title: oneLine(path || command || target),
    many: known?.[3] || "kez çağrıldı",
  };
}

const READ = new Set([TOOL.READ_FILE]);
const LOOK = new Set([TOOL.LIST_DIRECTORY, "directory_tree"]);
const FIND = new Set([TOOL.SEARCH_FILES, TOOL.FIND_FILES]);
const REPEATS = new Set([TOOL.BROWSER_CONTROL, TOOL.DESKTOP_CONTROL, TOOL.WEB_SEARCH, TOOL.WEB_FETCH_CONTENT, TOOL.RAG_SEARCH, TOOL.MEMORY_SEARCH, TOOL.MEMORY_ADD, TOOL.MANAGE_TODOS, TOOL.FIND_TOOL, TOOL.LIST_BACKGROUND_JOBS]);

/** Art arda gelen iki çağrının tek satırda toplanıp toplanmayacağını belirleyen anahtar; boşsa birleşmez. */
function family(block) {
  const { name, args } = toolCall(block);
  if (READ.has(name)) return "read";
  if (LOOK.has(name)) return "look";
  if (FIND.has(name)) return "find";
  if (name === TOOL.EDIT_FILE || name === TOOL.WRITE_FILE) {
    const path = args.path || args.file_path;
    return path ? `file:${pathKey(path)}` : "";
  }
  if (name === TOOL.POWERSHELL) return args.command && block.done ? `cmd:${oneLine(args.command)}` : "";
  if (name === TOOL.VIEW_BACKGROUND_JOB) return args.job_id ? `job:${args.job_id}` : "";
  return REPEATS.has(name) ? name : "";
}

/**
 * Bir iş grubundaki çağrıları satırlara böler. Aynı türden art arda çağrılar tek satırdır; arka plan işine sonradan
 * bakmak işin kendi satırına eklenir. `items` sırası değişmez, aradaki düşünmeler yerinde kalır.
 */
export function toolRuns(items) {
  const runs = [];
  const jobs = new Map();
  let thoughts = [];
  for (const it of items || []) {
    const b = it.block;
    if (b.type !== "tool") {
      if (b.type === "reasoning") thoughts.push(it);
      continue;
    }
    const { name, args } = toolCall(b);
    const jobRun = /^(view|stop)_background_job$/.test(name) ? jobs.get(String(args.job_id || "")) : null;
    const last = runs[runs.length - 1];
    const fam = family(b);
    if (jobRun) {
      jobRun.polls.push(b);
      if (thoughts.length) runs.push({ kind: "thoughts", items: thoughts, key: `d${thoughts[0].index}` });
    } else if (last?.kind === "tools" && fam && last.family === fam) {
      last.items.push(...thoughts, it);
      last.blocks.push(b);
    } else {
      if (thoughts.length) runs.push({ kind: "thoughts", items: thoughts, key: `d${thoughts[0].index}` });
      runs.push({ kind: "tools", family: fam, items: [it], blocks: [b], polls: [], key: `r${it.index}` });
    }
    thoughts = [];
    if (b.bgJobId && !jobRun) jobs.set(b.bgJobId, runs[runs.length - 1]);
  }
  if (thoughts.length) runs.push({ kind: "thoughts", items: thoughts, key: `d${thoughts[0].index}` });
  return runs;
}

/** Birleşmiş satırın sözü: "4 dosya okundu", "sepet.js, 3 düzenleme". */
export function describeRun(run) {
  const first = describeTool(run.blocks[0]);
  if (run.blocks.length === 1) return first;
  const last = describeTool(run.blocks[run.blocks.length - 1]);
  const n = run.blocks.length;
  if (run.family.startsWith("file:")) return { ...last, target: first.target, note: `${n} düzenleme` };
  if (run.family.startsWith("cmd:")) return { ...last, note: `${n} kez` };
  const names = [...new Set(run.blocks.map((b) => describeTool(b).target).filter(Boolean))];
  const files = run.family === "read" ? names.length || n : n;
  return { ...last, verb: `${files} ${first.many}`, target: names.join(", "), title: names.join("\n"), many: first.many };
}

/** Arama sonucundaki eşleşme ve okunan satır sayısı gibi, sağda duran kısa bilgi. */
export function resultNote(block) {
  if (!block?.done || block.isError || block.aborted) return "";
  const { name, args } = toolCall(block);
  const text = String(block.result || "");
  if (name === TOOL.READ_FILE) {
    const range = text.match(/^\[Satır ([^\]]+)\]/)?.[1];
    if (range) return `satır ${range.replace(/\s*\/.*$/, "")}`;
    return args.start_line && args.end_line ? `satır ${args.start_line}-${args.end_line}` : "";
  }
  if (name === TOOL.SEARCH_FILES && !args.files_only) {
    const hits = text.split("\n").filter((l) => /^\d+: /.test(l)).length;
    return hits ? `${hits} eşleşme` : "eşleşme yok";
  }
  return "";
}

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]|\u001b\][^\u0007]*(?:\u0007|\u001b\\)/g;

/** Terminal çıktısı: renk kodları atılır, aynı satırı yenileyen ilerleme çubuğunun yalnız son hâli kalır. */
export function terminalLines(text) {
  const lines = String(text || "").replace(ANSI, "").replace(/\r\n/g, "\n").replace(/\s+$/, "").split("\n").map((l) => l.replace(/\r+$/, "").split("\r").pop());
  // Çıktısı olmayan komutta sunucu yalnız çıkış kodunu yazar; hata kodu satırın kendisinde görünür.
  return lines.length === 1 && /^(\(exit code: -?\d+\))?$/.test(lines[0]) ? [] : lines;
}

const SESSION_DIR = /[A-Za-z]:[\\/](?:[^\\/\n:*?"<>|]+[\\/])*calismalar[\\/]sohbetler[\\/][^\\/\n:*?"<>|]+[\\/]/g;

/**
 * Hata ve komut çıktısının ekrandaki hâli: çalışma klasöründeki dosya kısa yoluyla yazılır, modele verilen
 * kurtarma ipucu gösterilmez. Kopyalanan metin ve modelin gördüğü sonuç değişmez.
 */
export function readableOutput(text, path = "") {
  let out = String(text || "").replace(/\n*\[KURTARMA İPUCU: [^\n]*\]\s*$/, "").replace(SESSION_DIR, "");
  const rel = String(path).replace(/^\.[\\/]/, "");
  if (rel && !/^([A-Za-z]:|[\\/])/.test(rel)) {
    const tail = rel.split(/[\\/]+/).map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("[\\\\/]");
    out = out.replace(new RegExp(`[A-Za-z]:[\\\\/](?:[^\\\\/\\n:*?"<>|]+[\\\\/])*${tail}(?![\\w.-])`, "gi"), () => rel);
  }
  return out;
}

const FINISHED_JOB_MS = 30 * 60 * 1000;

/**
 * Arka plandaki işler: sunucudaki süreçler ve çalışan yardımcılar. Bir iş tek satırdır; aynı komut hem sohbetteki
 * çağrısı hem süreci olarak iki kez yazmaz. Biten iş yarım saat daha görünür ki sonucu kaçmasın.
 */
export function backgroundTasks(server, messages, now = Date.now()) {
  const jobs = (server?.bg_jobs || [])
    .filter((j) => j.status === "running" || j.status === "queued" || now - (Number(j.started_at_ms) + Number(j.elapsed_ms || 0)) < FINISHED_JOB_MS)
    .map((j) => ({
      id: String(j.job_id || j.id),
      label: oneLine(j.command) || String(j.job_id || j.id),
      command: j.command || "",
      running: j.status === "running" || j.status === "queued",
      failed: j.status === "failed",
      stopped: j.status === "killed",
      exitCode: j.exit_code,
      startedAt: Number(j.started_at_ms) || 0,
      cancellable: true,
    }));
  const helper = (t) => ({ failed: false, stopped: false, running: true, exitCode: null, ...t });
  const tasks = (server?.tasks || [])
    .filter((t) => (t.status === "running" || t.status === "queued") && String(t.tool_name || t.tool || t.name) === "spawn_subagent")
    .map((t) => helper({ id: String(t.id || t.task_id), label: oneLine(t.title || t.command) || "Yardımcı", command: t.command || "", startedAt: Number(t.started_at_ms) || 0, cancellable: true }));
  const asked = (messages || []).flatMap((m) => (m?.role === "assistant" ? m.blocks || [] : []))
    .filter((b) => b.type === "tool" && !b.done && toolCall(b).name === "spawn_subagent")
    .map((b) => helper({ id: b.id, label: describeTool(b).target || "Yardımcı", command: describeTool(b).target, startedAt: b.startedAt || 0, cancellable: false }));
  // Sunucu yardımcının ne yaptığını bilmez; adı sohbetteki çağrıdan, durdurma numarası sunucudan gelir.
  const helpers = asked.map((a, i) => (tasks[i] ? { ...tasks[i], label: a.label, command: a.command } : a)).concat(tasks.slice(asked.length));
  return [...jobs, ...helpers].sort((a, b) => Number(b.running) - Number(a.running) || b.startedAt - a.startedAt);
}
