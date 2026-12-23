import { describe, expect, it } from "vitest";
import { fromText, keyFrom, marked, rowsOf, spellings, withValue } from "./values";

describe("fromText", () => {
  it("takes numbers the German and the English way", () => {
    expect(fromText("number", "1.234,56")).toBe(1234.56);
    expect(fromText("number", "1,234.56")).toBe(1234.56);
    expect(fromText("number", "1.234.567")).toBe(1234567);
    expect(fromText("number", "0,125")).toBe(0.125);
    expect(fromText("number", " 19 ")).toBe(19);
    expect(fromText("number", "-0.5")).toBe(-0.5);
  });
  it("turns a German date into the one the JSON holds", () => {
    expect(fromText("date", "1.2.2026")).toBe("2026-02-01");
  });
  it("keeps what does not fit, and treats nothing as nothing", () => {
    expect(fromText("number", "zwölf")).toBe("zwölf");
    expect(fromText("number", "12.500")).toBe("12.500");
    expect(fromText("number", "12,500")).toBe("12,500");
    expect(fromText("text", "  ")).toBeNull();
  });
});

describe("withValue", () => {
  it("changes one cell and leaves the given values alone", () => {
    const before = { items: [{ a: 1 }, { a: 2 }], x: "y" };
    expect(withValue(before, "items", 3, { row: 1, column: "a" })).toEqual({
      items: [{ a: 1 }, { a: 3 }],
      x: "y",
    });
    expect(before.items[1].a).toBe(2);
  });
});

describe("rowsOf", () => {
  it("survives rows that are none", () => {
    expect(rowsOf([null, 3, { a: 1 }])).toEqual([{}, {}, { a: 1 }]);
    expect(rowsOf("x")).toEqual([]);
  });
});

describe("marked", () => {
  const hits = (text: string, wanted: string[]) =>
    marked(text, wanted).filter((p) => p.isHit).map((p) => p.text);

  it("finds an amount and a date as they stand on a German invoice", () => {
    expect(hits("Summe 1.234,50 EUR", spellings("number", 1234.5))).toEqual(["1.234,50"]);
    expect(hits("vom 05.03.2026", spellings("date", "2026-03-05"))).toEqual(["05.03.2026"]);
  });
  it("does not mark a part of another number or word", () => {
    expect(hits("119,00 und 19 %", spellings("number", 19))).toEqual(["19"]);
    expect(hits("1.234,50", ["234,50"])).toEqual([]);
  });
  it("takes signs in the value literally", () => {
    expect(hits("Müller (GmbH) + Co.", ["Müller (GmbH) + Co."])).toEqual(["Müller (GmbH) + Co."]);
  });
});

describe("keyFrom", () => {
  it("makes a key a template accepts", () => {
    expect(keyFrom("Größe in m²", [])).toBe("groesse_in_m");
    expect(keyFrom("Total", ["total"])).toBe("total_2");
    expect(keyFrom("2.", [])).toBe("field");
  });
});
