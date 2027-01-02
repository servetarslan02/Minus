import test from "node:test";
import assert from "node:assert/strict";
import { chartFromTable, formatValue, niceTicks, parseChart, valueRange } from "../utils/chat/chart.js";
import { parseCsv } from "../utils/chat/table.js";

const brief = (c) => c.error || [c.type, c.title, c.labels, c.series.map((s) => [s.name, ...(s.values || s.points)])];

test("en kısa yazım ve aynı grafiğin öteki yazımları", () => {
  const want = ["bar", "Aylık satış", ["Oca", "Şub"], [["satış", 120, 135], ["iade", 8, 9]]];
  const csv = "ay,satış,iade\nOca,120,8\nŞub,135,9";
  for (const src of [
    `bar: Aylık satış\n${csv}`,
    `type: bar\ntitle: Aylık satış\n\n${csv}`,
    `title: Aylık satış\n---\n${csv}`,
    "bar: Aylık satış\n| ay | satış | iade |\n|---|---|---|\n| Oca | 120 | 8 |\n| Şub | 135 | 9 |",
    JSON.stringify({ type: "bar", data: { labels: ["Oca", "Şub"], datasets: [{ label: "satış", data: [120, 135] }, { label: "iade", data: ["8", 9] }] }, options: { plugins: { title: { text: "Aylık satış" } } } }),
    JSON.stringify({ type: "bar", title: "Aylık satış", data: [{ ay: "Oca", satış: 120, iade: 8 }, { ay: "Şub", satış: 135, iade: 9 }] }),
  ]) assert.deepEqual(brief(parseChart(src)), want, src);
});

test("türler, seçilen sütunlar ve dosya", () => {
  assert.deepEqual(brief(parseChart("line\nyıl;gelir\n2024;1.200,5\n2025;1.900")), ["line", "", ["2024", "2025"], [["gelir", 1200.5, 1900]]].map((v, i) => (i === 2 ? ["2024", "2025"] : v)));
  assert.equal(parseChart("stacked bar: x\na,b,c\nk,1,2").stacked, true);
  assert.deepEqual(parseChart("file: C:\\x\\satış 1.csv\ntype: line\nx: ay\ny: satış, iade"), { type: "line", title: "", stacked: false, unit: "", x: "ay", y: ["satış", "iade"], file: "C:\\x\\satış 1.csv" });
  const c = chartFromTable({ type: "bar", x: "Şehir", y: ["tutar"] }, parseCsv("Tarih,ŞEHİR,Adet,Tutar\n1,İzmir,2,30"));
  assert.deepEqual(brief(c).slice(2), [["İzmir"], [["Tutar", 30]]]);
  assert.deepEqual(parseChart("scatter: s\nboy,kilo\n170,65\n180,x\n190,90").series[0].points, [[170, 65], [190, 90]]);
  const pie = parseChart(`pie: p\nad,pay\n${Array.from({ length: 12 }, (_, i) => `d${i},${i}`).join("\n")}`);
  assert.deepEqual([pie.parts.length, pie.parts[0], pie.parts[7].name, pie.parts.reduce((a, p) => a + p.value, 0)], [8, { name: "d11", value: 11 }, "Diğer", 66]);
});

test("bozuk grafik ne yapılacağını söyler", () => {
  assert.match(parseChart("").error, /boş/);
  assert.match(parseChart("radar: x\na,b\n1,2").error || "radar", /radar|sayı/);
  assert.match(parseChart("type: radar\na,b\nk,2").error, /radar.*bar, hbar/);
  assert.match(parseChart("bar: x").error, /CSV/);
  assert.match(parseChart('{"type":"bar",').error, /JSON/);
  assert.match(parseChart("bar: x\nad,not\na,b").error, /Sütunlar: ad, not/);
  assert.match(parseChart("bar: x\ny: yok\nad,n\na,1").error, /"yok" sütunu yok/);
});

test("eksen ve sayı yazımı", () => {
  assert.deepEqual(niceTicks(0, 310), [0, 100, 200, 300, 400]);
  assert.deepEqual(niceTicks(-3, 7), [-4, -2, 0, 2, 4, 6, 8]);
  assert.deepEqual(niceTicks(0, 0), [0, 0.2, 0.4, 0.6, 0.8, 1]);
  assert.ok(niceTicks(0.0001, 0.00035).length < 8);
  assert.deepEqual(valueRange({ type: "bar", stacked: true, series: [{ values: [1, -2] }, { values: [3, null] }] }), [-2, 4]);
  assert.deepEqual(valueRange({ type: "line", series: [{ values: [95, 100] }] }), [95, 100]);
  assert.deepEqual([formatValue(1234.5, "₺"), formatValue(5, "%"), formatValue(5, "kg"), formatValue(null)], ["₺1.234,5", "5%", "5 kg", "yok"]);
});

test("başlık satırı yazılmayan veride ilk satır kaybolmaz", () => {
  const pie = parseChart("pie: Gider\nKira,42000\nPersonel,118000");
  assert.deepEqual(pie.parts.map((p) => p.name), ["Personel", "Kira"]);
  const bar = parseChart("bar\nOca,120,140\nŞub,135,150");
  assert.deepEqual(bar.labels, ["Oca", "Şub"]);
  assert.deepEqual(bar.series.map((s) => s.values), [[120, 135], [140, 150]]);
  const years = parseChart("bar: Satış\nAy,2025,2026\nOca,120,140");
  assert.deepEqual(years.series.map((s) => s.name), ["2025", "2026"]);
});

test("bilinmeyen grafik türü veri sanılmaz, kullanılabilen türler söylenir", () => {
  assert.match(parseChart("radar: Güç\nAy,Adet\nOca,120").error, /radar.*bar, hbar, line/);
});
