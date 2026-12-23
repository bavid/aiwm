import type { DocField, FieldKind, JsonObject, JsonValue } from "../../lib/doc-models";

/** What stands in the input for a value. */
export function toText(value: JsonValue | undefined): string {
  if (value === null || value === undefined) return "";
  return typeof value === "object" ? JSON.stringify(value) : String(value);
}

const GERMAN_NUMBER = /^-?(\d+|\d{1,3}(\.\d{3})+)(,\d+)?$/;
const ENGLISH_NUMBER = /^-?(\d+|\d{1,3}(,\d{3})+)(\.\d+)?$/;
/** 12.500 or 12,500: twelve thousand five hundred, or twelve and a half? */
const AMBIGUOUS_NUMBER = /^-?[1-9]\d{0,2}[.,]\d{3}$/;

function parseNumber(t: string): number | null {
  if (AMBIGUOUS_NUMBER.test(t)) return null;
  if (GERMAN_NUMBER.test(t)) return Number(t.replaceAll(".", "").replace(",", "."));
  return ENGLISH_NUMBER.test(t) ? Number(t.replaceAll(",", "")) : null;
}

/** The value typed into an input. Numbers may be typed the German way
 *  ("1.234,56") or the English one; one that can be read both ways is not
 *  guessed at. What does not fit its kind is kept as text: the check then
 *  names it, and nothing typed is lost. */
export function fromText(kind: FieldKind, text: string): JsonValue {
  const t = text.trim();
  if (t === "") return null;
  if (kind === "yes_no") return t === "true" ? true : t === "false" ? false : t;
  if (kind === "date") {
    const german = /^(\d{1,2})\.(\d{1,2})\.(\d{4})$/.exec(t);
    return german ? `${german[3]}-${german[2].padStart(2, "0")}-${german[1].padStart(2, "0")}` : t;
  }
  if (kind !== "number") return t;
  return parseNumber(t) ?? t;
}

/** `values` with one field, or one cell of a table, changed. */
export function withValue(
  values: JsonObject,
  key: string,
  value: JsonValue,
  cell?: { row: number; column: string },
): JsonObject {
  if (!cell) return { ...values, [key]: value };
  const rows = rowsOf(values[key]).map((row, i) =>
    i === cell.row ? { ...row, [cell.column]: value } : row,
  );
  return { ...values, [key]: rows };
}

export const rowsOf = (value: JsonValue | undefined): JsonObject[] =>
  Array.isArray(value)
    ? value.map((row) => (row !== null && typeof row === "object" && !Array.isArray(row) ? row : {}))
    : [];

export const emptyRow = (field: DocField): JsonObject =>
  Object.fromEntries((field.columns ?? []).map((c) => [c.key, null]));

/** The ways a value may stand on the page: German invoices write 1.234,56 and
 *  31.12.2026 where the JSON holds 1234.56 and 2026-12-31. */
export function spellings(kind: FieldKind, value: JsonValue | undefined): string[] {
  const text = toText(value);
  if (text === "") return [];
  if (kind === "number" && typeof value === "number") {
    const german = (digits: number) =>
      value.toLocaleString("de-DE", { minimumFractionDigits: digits, maximumFractionDigits: 4 });
    const fixed = value.toFixed(2);
    return [...new Set([german(2), german(0), fixed, fixed.replace(".", ","), text])];
  }
  const iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  if (kind === "date" && iso) {
    const [, y, m, d] = iso;
    return [text, `${d}.${m}.${y}`, `${Number(d)}.${Number(m)}.${y}`, `${d}.${m}.${y.slice(2)}`];
  }
  return [text];
}

/** `text` cut into pieces, those that show one of `wanted` marked. The first
 *  spelling that occurs wins, and only as a whole word or number. */
export function marked(text: string, wanted: string[]): { text: string; isHit: boolean }[] {
  for (const spelling of wanted) {
    const escaped = spelling.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\s+/g, "\\s+");
    const pattern = new RegExp(`(?<![\\p{L}\\d]|\\d[.,])(${escaped})(?![\\p{L}\\d]|[.,]\\d)`, "giu");
    const parts = text.split(pattern);
    if (parts.length > 1) {
      return parts.map((part, i) => ({ text: part, isHit: i % 2 === 1 }));
    }
  }
  return [{ text, isHit: false }];
}

/** A key for a new field, from its label. */
export function keyFrom(label: string, taken: string[]): string {
  const base =
    label
      .toLowerCase()
      .replaceAll("ä", "ae")
      .replaceAll("ö", "oe")
      .replaceAll("ü", "ue")
      .replaceAll("ß", "ss")
      .replace(/[^a-z0-9]+/g, "_")
      .replace(/^[^a-z]+|_+$/g, "")
      .slice(0, 36) || "field";
  let key = base;
  for (let n = 2; taken.includes(key); n++) key = `${base}_${n}`;
  return key;
}
