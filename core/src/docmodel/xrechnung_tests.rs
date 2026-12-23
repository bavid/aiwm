#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

use super::*;

fn sample() -> Value {
    json!({
        "invoice_number": "2026-0042", "invoice_date": "2026-12-01",
        "delivery_date": "2026-11-28", "due_date": "2026-12-15", "currency": "EUR",
        "buyer_reference": "04011000-12345-67", "order_number": "B-99",
        "seller_name": "Müller & Söhne GmbH", "seller_street": "Hauptstr. 1",
        "seller_postcode": "10115", "seller_city": "Berlin", "seller_country": "DE",
        "seller_vat_id": "DE 123456789", "seller_email": "rechnung@mueller.example",
        "seller_tax_number": "12/345/67890",
        "seller_contact": "Eva Müller", "seller_phone": "+49 30 1234567",
        "buyer_name": "Stadt Beispiel", "buyer_street": "Rathausplatz 1",
        "buyer_postcode": "20095", "buyer_city": "Hamburg", "buyer_country": "DE",
        "buyer_email": "eingang@stadt.example",
        "iban": "DE89 3704 0044 0532 0130 00", "payment_terms": "14 Tage netto",
        "items": [
            { "description": "Beratung <vor Ort>", "quantity": 7.5, "unit": "Std.",
              "unit_price": 95, "vat_rate": 19, "total": 712.5 },
            { "description": "Fachbuch", "quantity": 3, "unit": "Stk",
              "unit_price": 18.69, "vat_rate": 7, "total": 56.07 }
        ],
        "net_total": 768.57, "vat_total": 139.3, "gross_total": 907.87
    })
}

fn with(changes: Value) -> Value {
    let mut v = sample();
    for (k, new) in changes.as_object().unwrap() {
        v[k] = new.clone();
    }
    v
}

fn refused(changes: Value) -> Vec<String> {
    to_xml(&with(changes))
        .unwrap_err()
        .into_iter()
        .map(|p| p.path)
        .collect()
}

/// Two rates, an exempt invoice of a small business, reverse charge, and one
/// whose VAT was rounded per row.
fn variants() -> [(&'static str, Value); 4] {
    let row = |total: f64, rate: f64| {
        json!({ "description": "Leistung", "quantity": 1, "unit": "pauschal",
                "unit_price": total, "vat_rate": rate, "total": total })
    };
    [
        ("mixed-rates", sample()),
        (
            "small-business",
            with(json!({
                "seller_vat_id": null, "vat_exemption": "Steuerfrei nach § 19 UStG",
                "items": [row(500.0, 0.0)],
                "net_total": 500, "vat_total": 0, "gross_total": 500
            })),
        ),
        (
            "reverse-charge",
            with(json!({
                "buyer_vat_id": "ATU12345678", "buyer_country": "AT",
                "vat_exemption": "Steuerschuldnerschaft des Leistungsempfängers",
                "items": [row(1000.0, 0.0)],
                "net_total": 1000, "vat_total": 0, "gross_total": 1000
            })),
        ),
        (
            "rounded-per-row",
            with(json!({
                "items": [row(0.13, 19.0), row(0.13, 19.0), row(0.13, 19.0)],
                "net_total": 0.39, "vat_total": 0.06, "gross_total": 0.45
            })),
        ),
    ]
}

#[test]
fn a_complete_invoice_becomes_xml_with_calculated_vat() {
    let xml = to_xml(&sample()).unwrap();
    for part in [
        "Beratung &lt;vor Ort&gt;",
        "Müller &amp; Söhne GmbH",
        "<cbc:CompanyID>DE123456789</cbc:CompanyID>",
        "<cbc:ID>DE89370400440532013000</cbc:ID>",
        "unitCode=\"HUR\">7.5<",
        // 712.50 × 19 % = 135.375 → 135.38; 56.07 × 7 % = 3.92
        "<cbc:TaxAmount currencyID=\"EUR\">135.38</cbc:TaxAmount>",
        "<cbc:TaxAmount currencyID=\"EUR\">139.30</cbc:TaxAmount>",
        "<cbc:PayableAmount currencyID=\"EUR\">907.87</cbc:PayableAmount>",
    ] {
        assert!(xml.contains(part), "{part}\n{xml}");
    }
    assert!(!xml.contains("PayableRoundingAmount"));
}

#[test]
fn rounding_on_the_paper_is_stated_not_hidden() {
    let [.., (_, rounded)] = variants();
    let xml = to_xml(&rounded).unwrap();
    // 0.39 × 19 % = 0.0741 → 0.07, the paper charged 0.06.
    assert!(
        xml.contains("PayableRoundingAmount currencyID=\"EUR\">-0.01<"),
        "{xml}"
    );
}

#[test]
fn what_the_standard_needs_is_asked_for_not_guessed() {
    for (changes, path) in [
        (json!({ "buyer_reference": null }), "buyer_reference"),
        (json!({ "iban": "DE88370400440532013000" }), "iban"),
        (json!({ "currency": "Euro" }), "currency"),
        (json!({ "buyer_country": "Deutschland" }), "buyer_country"),
        (json!({ "seller_email": "mueller.example" }), "seller_email"),
        (
            json!({ "seller_vat_id": null, "seller_tax_number": null }),
            "seller_vat_id",
        ),
        (
            json!({ "due_date": null, "payment_terms": null }),
            "due_date",
        ),
        (
            json!({ "gross_total": 1000, "vat_total": 231.43 }),
            "gross_total",
        ),
    ] {
        assert_eq!(refused(changes), [path]);
    }
    let [_, (_, small), ..] = variants();
    let mut small = small;
    small["vat_exemption"] = Value::Null;
    assert_eq!(to_xml(&small).unwrap_err()[0].path, "vat_exemption");
}

#[test]
fn only_templates_with_the_invoice_fields_are_offered() {
    let mut t = invoice();
    assert!(is_supported(&t));
    t.fields.retain(|f| f.key != "iban");
    assert!(!is_supported(&t));
}

/// Writes the variants for the official validator, see
/// `docs/DOCUMENT_MODELS.md`: `AIWM_XRECHNUNG_OUT=<dir> cargo test … -- --ignored`.
#[test]
#[ignore = "writes files for the KoSIT validator"]
fn write_samples_for_the_official_validator() {
    let dir = std::path::PathBuf::from(std::env::var("AIWM_XRECHNUNG_OUT").unwrap());
    for (name, values) in variants() {
        std::fs::write(dir.join(format!("{name}.xml")), to_xml(&values).unwrap()).unwrap();
    }
}
