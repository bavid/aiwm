/** Dev-mock slice for the Documents page: one invoice template, a few
 *  documents in every state, and a scoreboard. */
import type {
  DocField,
  DocItem,
  DocItemDetail,
  DocProblem,
  DocTemplate,
  DocTemplateBody,
  FieldKind,
  JsonObject,
} from "./doc-models";

const field = (key: string, label: string, kind: FieldKind, required = true): DocField => ({
  key,
  label,
  kind,
  required,
  hint: "",
});

const INVOICE: DocTemplateBody = {
  name: "Invoice (XRechnung)",
  instruction: "The document is an invoice, mostly German. The seller wrote it and gets the money.",
  fields: [
    field("invoice_number", "Invoice number", "text"),
    field("invoice_date", "Invoice date", "date"),
    field("seller_name", "Seller: name", "text"),
    field("seller_vat_id", "Seller: VAT ID", "text", false),
    field("buyer_name", "Buyer: name", "text"),
    field("iban", "IBAN", "text"),
    {
      ...field("items", "Items", "rows"),
      columns: [
        field("description", "Description", "text"),
        field("quantity", "Quantity", "number"),
        field("unit_price", "Unit price", "number"),
        field("vat_rate", "VAT %", "number"),
        field("total", "Total", "number"),
      ],
    },
    field("net_total", "Net total", "number"),
    field("vat_total", "VAT total", "number"),
    field("gross_total", "Gross total", "number"),
  ],
};

const TEXT = `Tischlerei Nordlicht GmbH                          Hafenstraße 12, 24103 Kiel
USt-IdNr. DE123456789

An: Musterhaus Verwaltung KG
Am Markt 3
23552 Lübeck

RECHNUNG 2026-0147                                 Datum: 05.12.2026

Pos  Beschreibung                    Menge   Einzelpreis    MwSt      Gesamt
1    Einbauregal Eiche, 240 cm           2        640,00    19 %    1.280,00
2    Montage                            6,5        58,00    19 %      377,00

                                             Nettobetrag          1.657,00
                                             MwSt 19 %              314,83
                                             Rechnungsbetrag      1.971,83

Zahlbar bis 19.12.2026 auf IBAN DE02 1203 0000 0000 2020 51`;

const VALUES: JsonObject = {
  invoice_number: "2026-0147",
  invoice_date: "2026-12-05",
  seller_name: "Tischlerei Nordlicht GmbH",
  seller_vat_id: "DE123456789",
  buyer_name: "Musterhaus Verwaltung KG",
  iban: null,
  items: [
    { description: "Einbauregal Eiche, 240 cm", quantity: 2, unit_price: 640, vat_rate: 19, total: 1280 },
    { description: "Montage", quantity: 6.5, unit_price: 58, vat_rate: 19, total: 377 },
  ],
  net_total: 1657,
  vat_total: 314.83,
  gross_total: 1971.83,
};

const item = (n: number, state: Partial<DocItemDetail>): DocItemDetail => ({
  id: `doc-${n}`,
  file_name: `Rechnung-2026-${String(140 + n).padStart(4, "0")}.pdf`,
  is_read: true,
  read_by: "Qwen3 8B",
  problems: 0,
  error: null,
  for_testing: n % 5 === 0,
  verified_at: null,
  is_edited: false,
  text: TEXT,
  values: VALUES,
  problems_found: [],
  can_export: true,
  ...state,
});

let templates: { id: string; body: DocTemplateBody }[] = [{ id: "tpl-1", body: INVOICE }];
let items: DocItemDetail[] = [
  ...Array.from({ length: 11 }, (_, i) => item(i + 1, { verified_at: "2026-12-20T09:00:00Z" })),
  item(12, {}),
  item(13, { is_read: false, values: {}, read_by: null }),
  item(14, { error: "the document may be too long", is_read: false }),
];

function problemsOf(values: JsonObject): DocProblem[] {
  return INVOICE.fields
    .filter((f) => f.required && (values[f.key] === null || values[f.key] === undefined))
    .map((f) => ({ path: f.key, message: "missing" }));
}

const withProblems = (i: DocItemDetail): DocItemDetail => {
  const found = i.is_read ? problemsOf(i.values) : [];
  return { ...i, problems: found.length, problems_found: found };
};

const templateDto = ({ id, body }: (typeof templates)[number]): DocTemplate => {
  const mine = id === "tpl-1" ? items : [];
  return {
    id,
    template: body,
    documents: mine.length,
    verified_for_training: mine.filter((i) => i.verified_at && !i.for_testing).length,
    verified_for_testing: mine.filter((i) => i.verified_at && i.for_testing).length,
  };
};

/** `undefined`: not a command of this page. */
export function mockDocuments(cmd: string, a: Record<string, unknown>): unknown {
  const id = String(a.id ?? "");
  const body = (a.body ?? {}) as Record<string, unknown>;
  switch (cmd) {
    case "doc_overview":
      return {
        templates: templates.map(templateDto),
        invoice: INVOICE,
        bases: [
          { id: "qwen3-1.7b", name: "Qwen3 1.7B", missing_bytes: 5_909_404_345, vram_mb: 8000 },
        ],
        is_trainer_ready: true,
        min_verified: 10,
      };
    case "create_doc_template": {
      const made = { id: `tpl-${Date.now()}`, body: a.body as DocTemplateBody };
      templates = [...templates, made];
      return templateDto(made);
    }
    case "update_doc_template": {
      templates = templates.map((t) => (t.id === id ? { id, body: a.body as DocTemplateBody } : t));
      const found = templates.find((t) => t.id === id);
      return found ? templateDto(found) : null;
    }
    case "delete_doc_template":
      templates = templates.filter((t) => t.id !== id);
      return true;
    case "doc_items":
      return id === "tpl-1" ? (items.map(withProblems) satisfies DocItem[]) : [];
    case "add_doc_items":
      return { added: [], skipped: [{ file_name: "Scan.pdf", reason: "there is no text in this PDF, it is probably a scan" }] };
    case "doc_scores":
      if (id !== "tpl-1") return [];
      return [
        { model_id: "m-doc", model_name: "Invoice reader 2026-12-22", fields_right: 319, fields_total: 326, docs_right: 7, docs_total: 9, created_at: "2026-12-22T10:00:00Z" },
        { model_id: "m-qwen", model_name: "Qwen3 8B", fields_right: 281, fields_total: 326, docs_right: 2, docs_total: 9, created_at: "2026-12-21T10:00:00Z" },
      ];
    case "start_doc_job":
      throw new Error("The preview has no graphics card to run this on.");
    case "doc_item": {
      const found = items.find((i) => i.id === id);
      return found ? withProblems(found) : null;
    }
    case "save_doc_values":
      items = items.map((i) =>
        i.id === id
          ? {
              ...i,
              is_read: true,
              error: null,
              is_edited: true,
              values: body.values as JsonObject,
              verified_at: body.is_verified ? new Date().toISOString() : null,
            }
          : i,
      );
      return mockDocuments("doc_item", { id });
    case "delete_doc_item":
      items = items.filter((i) => i.id !== id);
      return true;
    case "doc_xrechnung":
      return { file_name: "Rechnung.xml", xml: "<Invoice/>", path: "E:\\AI\\data\\exports\\xrechnung\\Rechnung.xml" };
    default:
      return undefined;
  }
}
