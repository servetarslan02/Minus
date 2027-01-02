import { appSource } from "../tests/testAppSource.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { foldTr } from "../utils/chat/chatHelpers.js";
import { MAX_ROWS, filterRows, parseCsv } from "../utils/chat/table.js";

const read = (rel) => fs.readFileSync(new URL(rel, import.meta.url), "utf8");

const artifactSrc = read("../components/drawers/ArtifactDrawer.jsx");
const cmdPaletteSrc = ["palette/CommandPalette.jsx", "palette/usePaletteActions.js", "palette/PaletteDialog.jsx", "palette/PaletteSearch.jsx", "palette/PaletteList.jsx"].map((f) => read(`../components/${f}`)).join("\n");
const chatCmdsSrc = read("../hooks/chat/useChatCommands.js");
const appSrc = appSource() + read("../hooks/chat/useBusyQueueDrain.js") + read("../hooks/session/useReviewState.js");

test("ArtifactDrawer disables scripts for SVG previews", () => {
  assert.ok(
    artifactSrc.includes('sandbox={artifact.lang === "svg" ? "" : "allow-scripts"}'),
    "ArtifactDrawer must run SVG previews with empty sandbox (no scripts)"
  );
});

test("useChatCommands /effort includes medium and max and rejects invalid args", () => {
  assert.ok(
    chatCmdsSrc.includes('const order = ["off", "low", "medium", "high", "xhigh", "max"];'),
    "/effort slash command must include medium and max levels"
  );
  assert.ok(
    chatCmdsSrc.includes("if (arg && !order.includes(arg))"),
    "/effort slash command must reject invalid effort level instead of silently cycling"
  );
});

test("CommandPalette filters before slicing DOM results", () => {
  assert.ok(!cmdPaletteSrc.includes('models.filter((x) => x.kind !== "embedding").slice(0, 12)'));
  assert.ok(!cmdPaletteSrc.includes("skills.slice(0, 20)"));
  assert.ok(!cmdPaletteSrc.includes("sessions.slice(0, 15)"));
  assert.ok(cmdPaletteSrc.indexOf("words.every(") < cmdPaletteSrc.indexOf("shown[it.group] <="));
});

test("App.jsx re-enqueues popped message on busy race and memoizes fileSummary", () => {
  assert.ok(
    appSrc.includes("Pop edilmiş mesajı düşürme"),
    "App.jsx must re-enqueue popped messages when busy state returns during drain delay"
  );
  assert.ok(
    appSrc.includes("useMemo(\n    () => collectFileChanges(messages, { skip: acceptedCount, reverted }),"),
    "App.jsx must memoize collectFileChanges"
  );
  assert.ok(appSrc.includes("const currentSessionCtx = sessionId ? sessionCtxById[sessionId] || 0 : 0;"));
});

test("SVG kod bloğu betik çalıştıramayan resim olarak çizilir", () => {
  // Resim olarak açılan SVG'de betik hiç çalışmaz; eski boş sandbox'ın yerini tutar.
  const card = read("../components/media/CodeCard.jsx");
  assert.ok(card.includes("svgImage(text)") && card.includes("<Picture src={image.src}"));
  assert.ok(read("../utils/chat/safeHtml.js").includes("src: `data:image/svg+xml"));
});

test("MermaidBlock cleans up copy timer and KaggleJobsWidget skips hidden polling", () => {
  const mermaidSrc = read("../components/markdown/MermaidBlock.jsx");
  const kaggleSrc = read("../components/chat/kaggle/useKaggleJobs.js");
  assert.ok(read("../components/media/files.js").includes("clearTimeout("), "ortak kısa süreli bildirim zamanlayıcısını bırakmalı");
  assert.ok(mermaidSrc.includes("engine = null;"), "yüklenemeyen çizim motoru yeniden denenmeli");
  assert.ok(kaggleSrc.includes("document.hidden"));
});

test("Tablo yalnız yerel uçtan okur, satırı sınırlar, aynı adlı sütunları ayırır ve Türkçe arar", () => {
  const dtSrc = read("../components/markdown/DataTableCard.jsx");
  const files = read("../components/media/files.js");
  assert.ok(!/\bfetch\(/.test(dtSrc) && dtSrc.includes("fetchLocal("), "kimlik başlığı yalnız yerel uca giden ortak işlevde eklenir");
  assert.ok(files.includes("localMediaUrl("));
  const t = parseCsv("ad,ad,şehir\nA,B,IĞDIR\n");
  assert.equal(new Set(t.columns).size, 3);
  assert.equal(filterRows(t.rows, "ığdır").length, 1);
  assert.equal(filterRows(t.rows, "igdir").length, 0);
  assert.ok(MAX_ROWS <= 1_000_000);
});

test("HTML kendiliğinden çalışmaz, uzak dosya kendiliğinden yüklenmez", () => {
  const card = read("../components/media/CodeCard.jsx");
  assert.ok(card.includes("const [live, setLive] = useState(false);"));
  const frame = read("../components/media/WebFrame.jsx");
  assert.ok(frame.includes('sandbox="allow-scripts" referrerPolicy="no-referrer"'));
  assert.ok(!card.includes("<iframe") && !frame.includes("allow-same-origin"));
  // Uzak resim düğmeye basılmadan istenmez: davranışı gosterim.test.mjs sınar.
});

test("ArtifactDrawer uses local MermaidBlock instead of external CDN", () => {
  assert.ok(!artifactSrc.includes("cdn.jsdelivr.net"));
  assert.ok(artifactSrc.includes('const MermaidBlock = lazy(() => import("../markdown/MermaidBlock.jsx"))'));
});

test("Model3DViewer büyütünce yeniden kurulmaz, görünmezken çizmez, ekran kartını geri verir", () => {
  const view = read("../components/media/Model3DViewer.jsx");
  const scene = read("../components/media/scene3d.js");
  const deps = /\}, \[(awake[^\]]*)\]\);/.exec(view)?.[1] || "";
  assert.ok(deps.includes("src") && !/\bbig\b|\bspin\b|\bwire\b/.test(deps), "büyütme ve görünüm seçimi modeli yeniden yüklememeli");
  assert.ok(scene.includes("document.hidden") && scene.includes("visible(on)"));
  assert.ok(scene.includes("cancelAnimationFrame(raf)") && scene.includes("forceContextLoss()"));
  assert.ok(view.includes("fetchLocal(src"), "model yalnız yerel uçtan okunur");
  assert.ok(scene.includes("export function frame(camera"));
});

test("useChatStream executes builtin slash commands before streaming early return", () => {
  const streamSrc = read("../hooks/chat/sendTurn.js");
  const slashPos = streamSrc.indexOf("ranBuiltinCommand(deps, submission)");
  const guardPos = streamSrc.indexOf("if (deps.streaming || deps.streamingRef?.current) return;");
  assert.ok(slashPos > 0 && guardPos > slashPos, "Builtin slash commands must run before streaming guard");
});

test("main.jsx provides RootErrorBoundary and minus:live-error global dispatch", () => {
  const mainSrc = read("../main.jsx");
  assert.ok(mainSrc.includes("class RootErrorBoundary"));
  assert.ok(mainSrc.includes('new CustomEvent("minus:live-error"'));
});

test("CommandPalette uses Turkish locale-aware case folding", () => {
  assert.ok(/import \{ foldTr \} from ['"][./]+utils\/chat\/chatHelpers\.js['"]/.test(cmdPaletteSrc));
  assert.equal(foldTr("IŞIK İzmir ÇAĞRI"), foldTr("ışık izmir çağrı"));
});
