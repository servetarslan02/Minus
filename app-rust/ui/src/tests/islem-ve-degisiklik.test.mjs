import test from "node:test";
import assert from "node:assert/strict";
import { upsertToolBlock, groupAssistantBlocks, summarizeToolGroup, settleToolBlocks } from "../utils/chat/chatHelpers.js";
import { createApplyEventBatch } from "../utils/stream/sseEventBatch.js";
import { classifyTerminalLine } from "../utils/chat/codeTheme.js";
import { extractSessionFileChanges } from "../utils/app/floatingDockLayout.js";
import { clampMarks, collectFileChanges, lineDiff, newestFirst, toolDiffRows } from "../utils/files/fileChanges.js";
import { describeRun, describeTool, terminalLines, toolRuns } from "../utils/chat/toolActivity.js";
import { isOutput } from "../utils/files/media.js";
import { actionLine, EMPTY, panelReducer, plain } from "../utils/app/pcPanelState.js";

const tool = (name, args, extra = {}) => ({ type: "tool", id: `${name}-${JSON.stringify(args)}`, name, args: JSON.stringify(args), done: true, result: "", ...extra });
const turn = (...blocks) => [{ role: "assistant", blocks }];
const changed = (path, kind, added, removed, more = {}) => ({ path, kind, added, removed, snapshot: null, ...more });
const edit = (path, ...changes) => tool("edit_file", { path }, { fileChanges: changes });

test("gerçek kimliği geç gelen çağrı ikinci kart açmaz", () => {
  for (const realId of ["call_1767250000123_4", "chatcmpl-tool-9f", "call_a1b2"]) {
    let b = upsertToolBlock([], { id: "call_0_0", name: "powershell", argsDelta: '{"command":"npm', partial: true });
    b = upsertToolBlock(b, { id: realId, name: "powershell", argsReplace: '{"command":"npm test"}', partial: false });
    b = upsertToolBlock(b, { id: realId, name: "powershell", result: "tamam", done: true });
    assert.deepEqual(b.map((x) => [x.id, x.done]), [[realId, true]], realId);
  }
});

test("durdurulan yanıtın aracı çalışıyor görünmez", () => {
  const [stopped, finished] = settleToolBlocks([{ type: "tool", done: false, partial: true }, { type: "tool", done: true }]);
  assert.deepEqual([stopped.done, stopped.partial, stopped.aborted, finished.aborted], [true, false, true, undefined]);
  // Yeniden açılan sohbette bilgi sunucunun kaydından gelir.
  const call = upsertToolBlock([], { id: "a", name: "powershell", argsReplace: "{}" });
  for (const before of [call, []]) assert.equal(upsertToolBlock(before, { id: "a", name: "powershell", result: "x", aborted: true, done: true })[0].aborted, true);
});

test("aradaki düşünme ve boş metin aynı işi bölmez, çevresindeki düşünme dışarıda kalır", () => {
  const blocks = [
    { type: "reasoning", text: "ilk" },
    tool("read_file", { path: "a.js" }),
    { type: "text", text: "\n\n" },
    { type: "reasoning", text: "ara" },
    tool("read_file", { path: "b.js" }),
    { type: "reasoning", text: "ara 2" },
    tool("edit_file", { path: "b.js" }),
    { type: "reasoning", text: "son" },
    { type: "text", text: "Bitti." },
  ];
  const groups = groupAssistantBlocks(blocks);
  assert.deepEqual(groups.map((g) => g.kind), ["block", "tool_group", "block", "block"]);
  assert.equal(summarizeToolGroup(groups[1].items).total, 3);
  const runs = toolRuns(groups[1].items);
  assert.deepEqual(runs.map((r) => (r.kind === "tools" ? describeRun(r).verb : "düşünme")), ["2 dosya okundu", "düşünme", "Düzenlendi"]);
  assert.equal(describeRun(runs[0]).target, "a.js, b.js");
});

test("aynı dosyaya art arda düzenleme ve işe bakma tek satırdır, farklı komutlar ayrı kalır", () => {
  const items = (list) => list.map((block, index) => ({ block, index }));
  const edits = toolRuns(items([edit("C:\\p\\a.js"), edit("c:/p/A.js"), edit("C:\\p\\b.js")]));
  assert.deepEqual(edits.map((r) => r.blocks.length), [2, 1]);
  assert.equal(describeRun(edits[0]).note, "2 düzenleme");
  const job = { bgJobId: "job_3", isBackground: true };
  const runs = toolRuns(items([
    tool("run_background_job", { command: "npm run build" }, job),
    tool("powershell", { command: "dir" }),
    tool("view_background_job", { job_id: "job_3" }, { ...job, id: "x" }),
    tool("powershell", { command: "git status" }),
  ]));
  assert.deepEqual(runs.map((r) => [describeRun(r).target, r.polls.length]), [["npm run build", 1], ["dir", 0], ["git status", 0]]);
  assert.equal(describeTool(tool("call_expert_tool", { tool: "spawn_subagent", args: { task: "ara" } })).target, "ara");
});

test("sürerken ve başarısızken dosya değişmiş sayılmaz, komutun yaptığı değişiklik sayılır", () => {
  const args = { path: "C:\\p\\a.js", old_text: "a", new_text: "b" };
  assert.equal(extractSessionFileChanges(turn(tool("edit_file", args, { done: false, partial: true }))).files.length, 0);
  assert.equal(extractSessionFileChanges(turn(tool("edit_file", args, { isError: true }))).files.length, 0);
  // Çıkış kodu hata olan komut da dosya bırakmış olabilir.
  const shell = tool("powershell", { command: "…" }, {
    isError: true,
    fileChanges: [
      { path: "C:\\p\\yeni (1).txt", kind: "created", added: 2, removed: 0 },
      { path: "C:\\p\\sil.txt", kind: "deleted" },
      { path: "C:\\p\\son.js", from: "C:\\p\\ilk.js", kind: "renamed" },
    ],
  });
  const { files } = extractSessionFileChanges(turn(edit("C:\\p\\ilk.js", changed("C:\\p\\ilk.js", "modified", 1, 1, { snapshot: 7 })), shell));
  assert.deepEqual(files.map((f) => [f.name, f.kind, f.added, f.removed, f.since]), [
    ["yeni (1).txt", "created", 2, 0, null],
    ["sil.txt", "deleted", 0, 0, null],
    ["son.js", "renamed", 1, 1, 7],
  ]);
});

test("aynı dosya farklı yazılsa da tek kayıttır, sayılar netleşir, en yeni değişen üstte görünür", () => {
  const { files, totalMutations } = collectFileChanges(turn(
    edit("C:\\p\\a.js", changed("C:\\p\\a.js", "modified", 1, 1, { snapshot: 5 })),
    edit("C:\\p\\b.js", changed("C:\\p\\b.js", "created", 10, 0)),
    edit("c:/p/A.js", changed("c:/p/A.js", "modified", 2, 1, { snapshot: 5 })),
    edit("C:\\p\\a.js", changed("C:\\p\\a.js", "modified", 1, 0, { snapshot: 9 })),
    edit("C:\\p\\b.js", changed("C:\\p\\b.js", "modified", 1, 4, { snapshot: 8 })),
    edit("C:\\p\\a.js", changed("C:\\p\\a.js", "modified", 1, 3, { snapshot: 9 })),
  ));
  assert.equal(totalMutations, 6);
  assert.deepEqual(newestFirst(files).map((f) => [f.name, f.kind, f.added, f.removed, f.since]), [
    ["a.js", "modified", 3, 4, 5],
    ["b.js", "created", 7, 0, null],
  ]);
});

test("oluşturulup silinen dosya listede kalmaz; geri alınan dosya yeniden değişince döner", () => {
  const a = (n, snapshot) => edit("C:\\p\\a.js", changed("C:\\p\\a.js", "modified", n, 0, { snapshot }));
  const gone = turn(edit("C:\\p\\t.txt", changed("C:\\p\\t.txt", "created", 3, 0)), tool("powershell", {}, { fileChanges: [{ path: "C:\\p\\t.txt", kind: "deleted" }] }));
  assert.deepEqual(collectFileChanges(gone).files, []);
  const reverted = { "c:/p/a.js": 1 };
  const before = collectFileChanges(turn(a(5, 1)), { reverted });
  assert.deepEqual([before.files.length, before.reverted.length], [0, 1]);
  const after = collectFileChanges(turn(a(5, 1), a(2, 4)), { reverted });
  assert.deepEqual(after.files.map((f) => [f.added, f.since]), [[2, 4]]);
});

test("eski sohbetin düzenlemesi değişmeyen satırı değişmiş saymaz, girintiyi kaydırmaz", () => {
  const result = "Düzenlendi: C:\\p (2)\\a.js (Satır 4, 1 değişiklik, 90 bayt)\n```diff\n--- C:\\p (2)\\a.js\n+++ C:\\p (2)\\a.js\n@@ -4,3 +4,4 @@ Satır 4\n- f() {\n-   a();\n- }\n+ f() {\n+   a();\n+   b();\n+ }\n```";
  const [file] = extractSessionFileChanges(turn(tool("edit_file", { path: "a.js" }, { result }))).files;
  assert.deepEqual([file.path, file.added, file.removed], ["C:\\p (2)\\a.js", 1, 0]);
  assert.deepEqual(toolDiffRows(file.toolDiff).map((r) => [r.type, r.newLine, r.text]), [
    ["ctx", 4, "f() {"], ["ctx", 5, "  a();"], ["add", 6, "  b();"], ["ctx", 7, "}"],
  ]);
  assert.deepEqual(lineDiff("a\nb\nc\n", "a\nc\nd\n").map((r) => r.type), ["ctx", "del", "ctx", "add"]);
  assert.deepEqual(lineDiff("", "a\n").map((r) => r.type), ["add"]);
});

test("sunucunun ölçtüğü dosya değişikliği akıştan karta geçer", () => {
  let messages = [{ role: "assistant", live: true, blocks: [], meta: {} }];
  const apply = createApplyEventBatch({
    sid: "s", startTs: 1, turnMeta: {}, turnRef: { current: { decoded: 0, reasonTokens: 0 } }, autoSpeakRef: { current: false },
    setMessages: (f) => (messages = f(messages)), setSessionCtxById() {}, setBrowserOpen() {}, setBrowserRefreshTick() {},
  });
  apply([
    { type: "tool_call", tool_call: { id: "x", function: { name: "powershell", arguments: '{"command":"del a.txt"}' } } },
    { type: "tool_call_response", tool_call_id: "x", name: "powershell", response: "", file_changes: [{ path: "C:\\p\\a.txt", kind: "deleted" }] },
  ]);
  assert.deepEqual(extractSessionFileChanges(messages).files.map((f) => [f.name, f.kind]), [["a.txt", "deleted"]]);
});

test("başarılı test özeti kırmızı olmaz, ilerleme çubuğu tek satır kalır", () => {
  const red = classifyTerminalLine("error: x", false);
  for (const line of ["test result: ok. 5 passed; 0 failed", "Found 0 errors", "0 hata, 0 uyarı"]) assert.notEqual(classifyTerminalLine(line, false), red, line);
  assert.equal(classifyTerminalLine("2 failed, 0 errors", false), red);
  assert.deepEqual(terminalLines("\u001b[32mtamam\u001b[0m\r\n%10\r%50\r%100\r\n\r\n"), ["tamam", "%100"]);
});

test("mesaj silinince onay ve geri alma kayıtları kalan değişikliklere iner", () => {
  const change = (path) => ({ role: "assistant", blocks: [{ type: "tool", name: "edit_file", done: true, fileChanges: [{ path, kind: "modified", added: 1, removed: 0, snapshot: 1 }] }] });
  const marks = clampMarks(3, { "c:/b.txt": 3 }, [change("C:/a.txt")]);
  assert.deepEqual(marks, { accepted: 1, reverted: { "c:/b.txt": 1 } });
  const later = collectFileChanges([change("C:/a.txt"), change("C:/b.txt")], { skip: marks.accepted, reverted: marks.reverted });
  assert.deepEqual(later.files.map((f) => f.path), ["C:/b.txt"], "sonraki değişiklik gizlenmemeli");
});

test("çıktılar belge, resim ve sayfadır; kod ve ayar dosyaları sayılmaz", () => {
  const files = ["rapor.pdf", "C:/x/araba.glb", "sayfa.html", "not.md", "kod.py", "ayar.json", "stil.css", "adsız"];
  assert.deepEqual(files.filter(isOutput), ["rapor.pdf", "C:/x/araba.glb", "sayfa.html", "not.md"]);
});

test("bilgisayar adımı ne yapıldığını söyler, canlı panel son düşünceyi ve işi gösterir", () => {
  const pc = (toolName, args, extra) => describeTool(tool("desktop_control", { tool: toolName, args }, extra));
  const said = (d) => [d.verb, d.target].join(" ").trim();
  assert.equal(said(pc("click_element", { selector: "Button|Kaydet" }, { done: false })), "Tıklanıyor Kaydet");
  assert.equal(said(pc("click_element", { x: 500, y: 20 }, { result: 'Tıklandı: (500, 20), "Not Defteri" penceresi. Ekran' })), "Tıklandı Not Defteri");
  assert.equal(said(pc("open_application", { app_name: "Hesap Makinesi" }, { done: false })), "Program açılıyor Hesap Makinesi");
  assert.equal(said(pc("execute_sequence", { steps: [{ tool: "press_key_global", args: { key: "Ctrl+S" } }, { tool: "type_into_element", args: { text: "a" } }] })), 'Adımlar yapıldı Tuşa basıldı Ctrl+S, Yazıldı "a"');
  assert.equal(said(describeTool(tool("browser_control", { tool: "browser_navigate", args: { url: "https://a.test" } }))), "Sayfa açıldı https://a.test");

  const call = { type: "tool_call", tool_call: { id: "1", function: { name: "desktop_control", arguments: { tool: "capture_screenshot" } } } };
  let s = panelReducer(EMPTY, [{ type: "agent_choice_reasoning", content: "Önce " }, { type: "agent_choice_reasoning", content: "bakayım" }, call]);
  assert.deepEqual([s.thought, s.step, actionLine(s).verb], ["Önce bakayım", 1, "Ekrana bakılıyor"]);
  s = panelReducer(s, [{ type: "tool_call_response", tool_call_id: "1", is_error: false, response: "" }, { type: "agent_choice_reasoning", content: "Şimdi" }, { type: "ended", how: "done" }]);
  assert.deepEqual([s.thought, actionLine(s).verb, s.over], ["Şimdi", "Ekrana bakıldı", "done"]);
  assert.equal(plain("## Bitti\n\n**Toplam:** `15`"), "Bitti\nToplam: 15");
});
