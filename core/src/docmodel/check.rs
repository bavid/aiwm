//! What is wrong with the values of one document: missing, of the wrong type,
//! or sums that do not add up. Shown next to the field; the user decides.

use serde::Serialize;
use serde_json::Value;
use time::macros::format_description;
use time::Date;

use super::template::{Field, FieldKind, Template};

/// Rounding every row to cents can move a sum by a few of them.
const CENT_TOLERANCE: f64 = 0.02;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// `net_total`, or `items.2.quantity` for the third row.
    pub path: String,
    pub message: String,
}

fn problem(path: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        path: path.into(),
        message: message.into(),
    }
}

pub fn problems(template: &Template, values: &Value) -> Vec<Problem> {
    let mut out = Vec::new();
    check_fields(&template.fields, values, "", &mut out);
    check_sums(values, &mut out);
    out
}

fn check_fields(fields: &[Field], values: &Value, prefix: &str, out: &mut Vec<Problem>) {
    for f in fields {
        let path = format!("{prefix}{}", f.key);
        let value = values.get(&f.key).unwrap_or(&Value::Null);
        let is_missing = match value {
            Value::Null => true,
            Value::String(s) => s.trim().is_empty(),
            Value::Array(rows) => rows.is_empty(),
            _ => false,
        };
        if is_missing {
            if f.required {
                out.push(problem(path, "missing"));
            }
            continue;
        }
        match (f.kind, value) {
            (FieldKind::Text, Value::String(_))
            | (FieldKind::Number, Value::Number(_))
            | (FieldKind::YesNo, Value::Bool(_)) => {}
            (FieldKind::Date, Value::String(s)) if parse_date(s).is_some() => {}
            (FieldKind::Rows, Value::Array(rows)) => {
                for (i, row) in rows.iter().enumerate() {
                    check_fields(&f.columns, row, &format!("{path}.{i}."), out);
                }
            }
            (FieldKind::Date, _) => out.push(problem(path, "not a date (YYYY-MM-DD)")),
            (FieldKind::Number, _) => out.push(problem(path, "not a number")),
            (FieldKind::YesNo, _) => out.push(problem(path, "not yes or no")),
            (FieldKind::Text, _) => out.push(problem(path, "not a text")),
            (FieldKind::Rows, _) => out.push(problem(path, "not a table")),
        }
    }
}

pub(super) fn parse_date(s: &str) -> Option<Date> {
    Date::parse(s, format_description!("[year]-[month]-[day]")).ok()
}

/// The sums of an invoice. Applies to any template that uses the same keys and
/// stays silent about values that are not there.
fn check_sums(values: &Value, out: &mut Vec<Problem>) {
    let number = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64);
    let differs = |a: f64, b: f64| (a - b).abs() > CENT_TOLERANCE + 1e-9;

    let rows = values.get("items").and_then(Value::as_array);
    if let Some(rows) = rows.filter(|r| !r.is_empty()) {
        for (i, row) in rows.iter().enumerate() {
            let (Some(quantity), Some(price), Some(total)) = (
                number(row, "quantity"),
                number(row, "unit_price"),
                number(row, "total"),
            ) else {
                continue;
            };
            if differs(quantity * price, total) {
                out.push(problem(
                    format!("items.{i}.total"),
                    format!("{quantity} × {price} is {:.2}", quantity * price),
                ));
            }
        }
        let sum: Option<f64> = rows.iter().map(|r| number(r, "total")).sum();
        if let (Some(sum), Some(net)) = (sum, number(values, "net_total")) {
            if differs(sum, net) {
                out.push(problem("net_total", format!("the rows add up to {sum:.2}")));
            }
        }
    }
    if let (Some(net), Some(vat), Some(gross)) = (
        number(values, "net_total"),
        number(values, "vat_total"),
        number(values, "gross_total"),
    ) {
        if differs(net + vat, gross) {
            out.push(problem(
                "gross_total",
                format!("net and VAT add up to {:.2}", net + vat),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::template::invoice;
    use super::*;

    fn paths(values: Value) -> Vec<String> {
        problems(&invoice(), &values)
            .into_iter()
            .map(|p| p.path)
            .collect()
    }

    #[test]
    fn missing_and_misshapen_values_are_named() {
        let found = paths(json!({
            "invoice_number": " ", "invoice_date": "2026-02-30", "currency": 5,
            "items": [{ "description": "A", "quantity": "2" }]
        }));
        for path in [
            "invoice_number",
            "invoice_date",
            "currency",
            "items.0.quantity",
            "iban",
        ] {
            assert!(found.contains(&path.to_string()), "{path}: {found:?}");
        }
        assert!(!found.contains(&"due_date".to_string()), "optional");
    }

    #[test]
    fn sums_that_do_not_add_up_are_named() {
        let found = paths(json!({
            "items": [
                { "quantity": 3, "unit_price": 33.333, "total": 100 },
                { "quantity": 2, "unit_price": 10, "total": 25 }
            ],
            "net_total": 120, "vat_total": 22.8, "gross_total": 150
        }));
        assert!(found.contains(&"items.1.total".to_string()));
        assert!(
            !found.contains(&"items.0.total".to_string()),
            "within a cent"
        );
        assert!(found.contains(&"net_total".to_string()));
        assert!(found.contains(&"gross_total".to_string()));
    }
}
