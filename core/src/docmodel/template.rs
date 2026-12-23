//! What to read out of a document: named fields, the JSON Schema that forces a
//! model to answer in their shape, and the prompt.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::{CoreError, Result};

/// The built-in template [`super::xrechnung`] can write as an invoice file.
pub const INVOICE_ID: &str = "invoice";

const MAX_FIELDS: usize = 80;
const MAX_KEY_LEN: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Number,
    Date,
    YesNo,
    /// A table: rows with their own fields.
    Rows,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// Name in the JSON, e.g. `invoice_number`.
    pub key: String,
    /// Name on the screen.
    pub label: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub required: bool,
    /// Tells the model what belongs here.
    #[serde(default)]
    pub hint: String,
    /// Columns of a [`FieldKind::Rows`] field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    /// What kind of document this is and what to look out for.
    #[serde(default)]
    pub instruction: String,
    pub fields: Vec<Field>,
}

impl Template {
    /// Refuses a template no model could be asked to fill.
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(refusal("give the template a name"));
        }
        validate_fields(&self.fields, false)
    }

    /// The JSON Schema llama.cpp holds the answer to. Every key is present in
    /// every answer; a value the document does not state is `null`, so a model
    /// is never pushed into making one up.
    pub fn schema(&self) -> Value {
        object_schema(&self.fields)
    }

    /// The one prompt for reading and for training: a model trained on another
    /// wording than it is asked with has learned nothing.
    pub fn prompt(&self, document: &str) -> String {
        let mut out = String::from(
            "Read the document and answer with one JSON object. Copy values exactly as they \
             are meant, never invent one: what the document does not state is null. Dates as \
             YYYY-MM-DD, numbers with a point and without thousands separators.\n",
        );
        if !self.instruction.trim().is_empty() {
            out.push_str(self.instruction.trim());
            out.push('\n');
        }
        out.push_str("\nFields:\n");
        describe(&self.fields, 0, &mut out);
        out.push_str("\nDocument:\n");
        out.push_str(document.trim());
        out
    }

    /// Whether this template asks for something `older` did not: values
    /// confirmed for `older` then say nothing about it.
    pub fn asks_more_than(&self, older: &Self) -> bool {
        fn has_new(new: &[Field], old: &[Field]) -> bool {
            new.iter().any(|n| {
                old.iter()
                    .find(|o| o.key == n.key && o.kind == n.kind)
                    .is_none_or(|o| has_new(&n.columns, &o.columns))
            })
        }
        has_new(&self.fields, &older.fields)
    }

    /// `value` with exactly this template's keys, in its order: missing ones
    /// become `null` (tables: empty), unknown ones are dropped.
    pub fn normalize(&self, value: &Value) -> Value {
        normalize_object(&self.fields, value)
    }
}

fn refusal(message: impl Into<String>) -> CoreError {
    CoreError::Config(message.into())
}

fn validate_fields(fields: &[Field], is_nested: bool) -> Result<()> {
    if fields.is_empty() || fields.len() > MAX_FIELDS {
        return Err(refusal(format!(
            "a template needs 1 to {MAX_FIELDS} fields"
        )));
    }
    for (i, field) in fields.iter().enumerate() {
        let key = field.key.as_str();
        let is_well_formed = key.starts_with(|c: char| c.is_ascii_lowercase())
            && key.len() <= MAX_KEY_LEN
            && key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !is_well_formed {
            return Err(refusal(format!(
                "the key {key:?} may only hold a-z, 0-9 and _, and starts with a letter"
            )));
        }
        if fields[..i].iter().any(|f| f.key == field.key) {
            return Err(refusal(format!("the key {key:?} is used twice")));
        }
        match (field.kind, is_nested) {
            (FieldKind::Rows, true) => {
                return Err(refusal(format!("{key:?}: a table cannot hold a table")));
            }
            (FieldKind::Rows, false) => validate_fields(&field.columns, true)?,
            _ => {}
        }
    }
    Ok(())
}

fn object_schema(fields: &[Field]) -> Value {
    let properties: Map<String, Value> = fields
        .iter()
        .map(|f| (f.key.clone(), field_schema(f)))
        .collect();
    let keys: Vec<&str> = fields.iter().map(|f| f.key.as_str()).collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": keys,
        "additionalProperties": false,
    })
}

fn field_schema(field: &Field) -> Value {
    match field.kind {
        FieldKind::Text => json!({ "type": ["string", "null"] }),
        FieldKind::Number => json!({ "type": ["number", "null"] }),
        FieldKind::YesNo => json!({ "type": ["boolean", "null"] }),
        FieldKind::Date => json!({
            "anyOf": [
                { "type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$" },
                { "type": "null" },
            ]
        }),
        FieldKind::Rows => json!({ "type": "array", "items": object_schema(&field.columns) }),
    }
}

fn describe(fields: &[Field], depth: usize, out: &mut String) {
    for f in fields {
        let kind = match f.kind {
            FieldKind::Text => "text",
            FieldKind::Number => "number",
            FieldKind::Date => "date",
            FieldKind::YesNo => "true or false",
            FieldKind::Rows => "list, one entry per row",
        };
        let hint = if f.hint.trim().is_empty() {
            f.label.trim()
        } else {
            f.hint.trim()
        };
        out.push_str(&format!(
            "{}- {} ({kind}): {hint}\n",
            "  ".repeat(depth),
            f.key
        ));
        describe(&f.columns, depth + 1, out);
    }
}

fn normalize_object(fields: &[Field], value: &Value) -> Value {
    let entries = fields.iter().map(|f| {
        let given = value.get(&f.key);
        let clean = match f.kind {
            FieldKind::Rows => Value::Array(
                given
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .map(|r| normalize_object(&f.columns, r))
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            _ => match given {
                Some(Value::String(s)) if s.trim().is_empty() => Value::Null,
                Some(v) => v.clone(),
                None => Value::Null,
            },
        };
        (f.key.clone(), clean)
    });
    Value::Object(entries.collect())
}

fn field(key: &str, label: &str, kind: FieldKind, required: bool, hint: &str) -> Field {
    Field {
        key: key.into(),
        label: label.into(),
        kind,
        required,
        hint: hint.into(),
        columns: Vec::new(),
    }
}

/// Everything an XRechnung must hold, as far as a paper invoice states it.
pub fn invoice() -> Template {
    use FieldKind::{Date, Number, Rows, Text};
    let party = |who: &str, label: &str| {
        let f = |part: &str, name: &str, required: bool, hint: &str| {
            field(
                &format!("{who}_{part}"),
                &format!("{label}: {name}"),
                Text,
                required,
                hint,
            )
        };
        vec![
            f(
                "name",
                "name",
                true,
                "company or person, without the address",
            ),
            f("street", "street", false, "street and house number"),
            f("postcode", "postcode", true, "only the postcode"),
            f("city", "city", true, "only the city"),
            f("country", "country", true, "two letters, DE for Germany"),
            f(
                "vat_id",
                "VAT ID",
                false,
                "USt-IdNr., for example DE123456789",
            ),
            f("email", "e-mail", true, "e-mail address"),
        ]
    };
    let mut fields = vec![
        field(
            "invoice_number",
            "Invoice number",
            Text,
            true,
            "Rechnungsnummer",
        ),
        field("invoice_date", "Invoice date", Date, true, "Rechnungsdatum"),
        field(
            "delivery_date",
            "Delivery date",
            Date,
            false,
            "Liefer- or Leistungsdatum",
        ),
        field(
            "due_date",
            "Due date",
            Date,
            false,
            "date the payment is due",
        ),
        field(
            "currency",
            "Currency",
            Text,
            true,
            "three letters, EUR for euro",
        ),
        field(
            "buyer_reference",
            "Buyer reference",
            Text,
            true,
            "Leitweg-ID or the reference the buyer asked for",
        ),
        field(
            "order_number",
            "Order number",
            Text,
            false,
            "Bestellnummer of the buyer",
        ),
    ];
    fields.extend(party("seller", "Seller"));
    fields.extend([
        field(
            "seller_tax_number",
            "Seller: tax number",
            Text,
            false,
            "Steuernummer",
        ),
        field(
            "seller_contact",
            "Seller: contact",
            Text,
            true,
            "contact person or department",
        ),
        field("seller_phone", "Seller: phone", Text, true, "phone number"),
    ]);
    fields.extend(party("buyer", "Buyer"));
    fields.extend([
        field("iban", "IBAN", Text, true, "account the money goes to"),
        field("bic", "BIC", Text, false, "BIC of that account"),
        field(
            "payment_terms",
            "Payment terms",
            Text,
            false,
            "Zahlungsbedingungen, as written",
        ),
        Field {
            columns: vec![
                field("description", "Description", Text, true, "what was sold"),
                field("quantity", "Quantity", Number, true, "amount"),
                field(
                    "unit",
                    "Unit",
                    Text,
                    false,
                    "as written, for example Stk or Std",
                ),
                field(
                    "unit_price",
                    "Unit price",
                    Number,
                    true,
                    "net price of one unit",
                ),
                field("vat_rate", "VAT %", Number, true, "19, 7 or 0"),
                field("total", "Total", Number, true, "net amount of the row"),
            ],
            ..field(
                "items",
                "Items",
                Rows,
                true,
                "every position of the invoice",
            )
        },
        field("net_total", "Net total", Number, true, "sum before VAT"),
        field("vat_total", "VAT total", Number, true, "sum of the VAT"),
        field(
            "gross_total",
            "Gross total",
            Number,
            true,
            "sum to pay, with VAT",
        ),
        field(
            "vat_exemption",
            "Reason without VAT",
            Text,
            false,
            "why no VAT is charged, as written, for example § 19 UStG",
        ),
        field(
            "note",
            "Note",
            Text,
            false,
            "remarks that matter for the invoice",
        ),
    ]);
    Template {
        name: "Invoice (XRechnung)".into(),
        instruction: "The document is an invoice, mostly German. The seller wrote it and gets \
                      the money, the buyer pays."
            .into(),
        fields,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invoice_template_is_valid() {
        invoice().validate().unwrap();
    }

    #[test]
    fn only_new_fields_and_columns_ask_for_more() {
        let old = invoice();
        let mut same = old.clone();
        same.fields[0].label = "Nr.".into();
        same.fields.reverse();
        same.fields.pop();
        assert!(!same.asks_more_than(&old));

        let mut more = old.clone();
        more.fields[0].key = "renamed".into();
        assert!(more.asks_more_than(&old));

        let mut column = old.clone();
        let rows = column.fields.iter_mut().find(|f| !f.columns.is_empty());
        rows.unwrap().columns[0].key = "renamed".into();
        assert!(column.asks_more_than(&old));
    }

    #[test]
    fn a_template_a_model_could_not_fill_is_refused() {
        let with = |fields: Vec<Field>| Template {
            name: "T".into(),
            instruction: String::new(),
            fields,
        };
        let text = |key: &str| field(key, "L", FieldKind::Text, false, "");
        let table = |columns| Field {
            columns,
            ..field("rows", "R", FieldKind::Rows, false, "")
        };
        assert!(with(vec![]).validate().is_err());
        assert!(with(vec![text("a"), text("a")]).validate().is_err());
        for key in ["", "Total", "1a", "a b", "a\"b", "_x"] {
            assert!(with(vec![text(key)]).validate().is_err(), "{key}");
        }
        assert!(with(vec![table(vec![])]).validate().is_err());
        assert!(with(vec![table(vec![table(vec![text("a")])])])
            .validate()
            .is_err());
        assert!(with(vec![table(vec![text("a")])]).validate().is_ok());
    }

    #[test]
    fn the_schema_asks_for_every_key_and_allows_null() {
        let schema = invoice().schema();
        assert_eq!(
            schema["required"].as_array().unwrap().len(),
            invoice().fields.len()
        );
        assert_eq!(schema["properties"]["iban"]["type"][1], "null");
        assert_eq!(
            schema["properties"]["items"]["items"]["properties"]["quantity"]["type"][0],
            "number"
        );
    }

    #[test]
    fn normalize_keeps_the_templates_keys_in_its_order() {
        let t = invoice();
        let v = t.normalize(&json!({
            "gross_total": 1, "surprise": true, "iban": "  ",
            "items": [{ "unit": "Stk", "x": 1 }]
        }));
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), t.fields.len());
        assert!(v["iban"].is_null() && v.get("surprise").is_none());
        assert_eq!(v["items"][0].as_object().unwrap().len(), 6);
    }

    #[test]
    fn the_prompt_names_every_field_and_ends_with_the_document() {
        let p = invoice().prompt("  RECHNUNG 7 ");
        assert!(p.contains("- items (list") && p.contains("  - unit_price (number)"));
        assert!(p.ends_with("Document:\nRECHNUNG 7"));
    }
}
