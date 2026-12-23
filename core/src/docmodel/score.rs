//! How many fields a model got right, compared with what the user confirmed.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::template::{Field, FieldKind, Template};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    pub right: u32,
    pub total: u32,
}

impl Score {
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            right: self.right + other.right,
            total: self.total + other.total,
        }
    }
}

/// Counts every field; in a table every cell, and a row too many or too few
/// counts as wrong cells. A field both sides leave empty is right.
pub fn score(template: &Template, expected: &Value, actual: &Value) -> Score {
    score_fields(&template.fields, expected, actual)
}

fn score_fields(fields: &[Field], expected: &Value, actual: &Value) -> Score {
    fields
        .iter()
        .map(|f| {
            let (e, a) = (value_of(expected, &f.key), value_of(actual, &f.key));
            if f.kind != FieldKind::Rows {
                return Score {
                    right: u32::from(is_same(f.kind, e, a)),
                    total: 1,
                };
            }
            let rows = |v: &Value| v.as_array().cloned().unwrap_or_default();
            let (e, a) = (rows(e), rows(a));
            (0..e.len().max(a.len()))
                .map(|i| match (e.get(i), a.get(i)) {
                    (Some(e), Some(a)) => score_fields(&f.columns, e, a),
                    _ => Score {
                        right: 0,
                        total: u32::try_from(f.columns.len()).unwrap_or(u32::MAX),
                    },
                })
                .fold(Score::default(), Score::plus)
        })
        .fold(Score::default(), Score::plus)
}

fn value_of<'a>(object: &'a Value, key: &str) -> &'a Value {
    object.get(key).unwrap_or(&Value::Null)
}

fn is_same(kind: FieldKind, a: &Value, b: &Value) -> bool {
    match (kind, a.as_f64(), b.as_f64()) {
        (FieldKind::Number, Some(a), Some(b)) => (a - b).abs() < 0.005,
        _ => plain(a) == plain(b),
    }
}

/// Text without the differences nobody would call a mistake.
fn plain(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => {
            let words: Vec<&str> = s.split_whitespace().collect();
            Some(words.join(" ").to_lowercase()).filter(|s| !s.is_empty())
        }
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::template::invoice;
    use super::*;

    #[test]
    fn equal_answers_score_full_marks_whatever_the_spelling() {
        let t = invoice();
        let e = json!({ "seller_name": "Müller  GmbH", "net_total": 10, "note": null });
        let a = json!({ "seller_name": "müller gmbh ", "net_total": 10.0, "note": "" });
        let s = score(&t, &e, &a);
        assert_eq!(s.right, s.total);
    }

    #[test]
    fn wrong_values_and_missing_rows_cost_points() {
        let t = invoice();
        let row = json!({ "description": "A", "quantity": 1 });
        let e = json!({ "currency": "EUR", "items": [row, row] });
        let a = json!({ "currency": "USD", "items": [row] });
        let s = score(&t, &e, &a);
        assert_eq!(s.total - s.right, 1 + 6);
    }
}
