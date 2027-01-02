import test from "node:test";
import assert from "node:assert/strict";
import { csvReader, describeColumns, filterRows, jsonTable, parseCsv, readNumber, sortRows, toCsv, usesComma } from "../utils/chat/table.js";

test("CSV: tırnak, ayırıcı, satır sonu, eksik ve tekrar eden sütun", () => {
  const t = parseCsv('\uFEFFAd;Not;Not\r\n"Ayşe ""A""";"bir; iki\nüç";x\r\n\r\nB\r\n');
  assert.deepEqual(t.columns, ["Ad", "Not", "Not (2)"]);
  assert.deepEqual(t.rows, [['Ayşe "A"', "bir; iki\nüç", "x"], ["B"]]);
  assert.deepEqual(parseCsv("a\tb,c\n1\t2,5").columns, ["a", "b,c"]);
  assert.deepEqual(parseCsv(""), { columns: [], rows: [] });
  assert.deepEqual(parseCsv('a,b\n"kapanmamış,1\n2').rows, [["kapanmamış,1\n2"]]);
  assert.deepEqual(parseCsv("__proto__,constructor\n1,2").columns, ["__proto__", "constructor"]);
});

test("CSV nereden bölünürse bölünsün aynı okunur", () => {
  const text = 'a,b\n"x ""y"" z",1\n"çok\nsatır",2\r\nson,"3"\n';
  const want = parseCsv(text);
  for (let i = 1; i < text.length; i += 1) {
    const r = csvReader();
    r.push(text.slice(0, i));
    r.push(text.slice(i));
    assert.deepEqual(r.end().slice(1), want.rows, `${i}. harften bölündü`);
  }
});

test("Türkçe ve İngilizce yazılmış sayılar doğru sıralanır", () => {
  assert.equal(readNumber("9.320,82", true), 9320.82);
  assert.equal(readNumber("$1,234.50", false), 1234.5);
  assert.equal(readNumber("−%5", true), NaN);
  assert.equal(readNumber("2026-01-02", true), NaN);
  assert.ok(usesComma(["9.320,82", "12"]) && !usesComma(["1,234.50", "3.5"]) && usesComma(["1.234.567"]));
  const rows = [["9.320,82", "İzmir"], ["", "Ağrı"], ["70,5", "Iğdır"], ["1.000", "Çorum"]];
  const [num, city] = describeColumns({ columns: ["Tutar", "Şehir"], rows });
  assert.ok(num.numeric && !city.numeric);
  const all = filterRows(rows, "");
  assert.deepEqual(sortRows(rows, all, 0, num, "asc"), [2, 3, 0, 1]);
  assert.deepEqual(sortRows(rows, all, 0, num, "desc"), [0, 3, 2, 1]);
  assert.deepEqual(sortRows(rows, all, 1, city, "asc").map((i) => rows[i][1]), ["Ağrı", "Çorum", "Iğdır", "İzmir"]);
  assert.deepEqual(filterRows(rows, "izmir"), [0]);
  assert.deepEqual(filterRows(rows, "ığ 70"), [2]);
});

test("JSON listesi tablo olur, ayar dosyası olmaz; dışa aktarılan CSV geri okunur", () => {
  const t = jsonTable({ toplam: 2, kayıtlar: [{ ad: "a", konum: { x: 1 } }, { ad: "b", ek: null }] });
  assert.deepEqual(t, { columns: ["ad", "konum", "ek"], rows: [["a", '{"x":1}', ""], ["b", "", ""]] });
  for (const other of [{ a: 1 }, [1, 2], [[1, 2]], null, "x", []]) assert.equal(jsonTable(other), null);
  const own = { columns: ["a", "b"], rows: [['tır"nak', "x;y"], ["1\n2", ""]] };
  assert.deepEqual(parseCsv(toCsv(own)), own);
});
