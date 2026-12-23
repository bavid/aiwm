//! Writes confirmed invoice values as an XRechnung 3.0 (UBL 2.1 syntax).
//!
//! Nothing is guessed: a value the standard demands and the document does not
//! hold is a [`Problem`], not a default. The totals are calculated from the
//! rows the way the standard does it, and must match the ones on the document.
//! Checked against the official KoSIT validator (`docs/DOCUMENT_MODELS.md`).

use std::collections::BTreeMap;

use serde_json::Value;

use super::check::{problems, Problem};
use super::template::{invoice, Template};

const CUSTOMIZATION: &str = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
const PROFILE: &str = "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0";
/// Per-row rounding on the paper may differ from the standard's per-rate
/// rounding by this much; it is then stated as a rounding amount.
const MAX_ROUNDING_CENTS: i64 = 2;

/// Whether documents of this template can become an XRechnung: it has every
/// field the built-in invoice template requires.
pub fn is_supported(template: &Template) -> bool {
    invoice().fields.iter().filter(|f| f.required).all(|f| {
        template
            .fields
            .iter()
            .find(|t| t.key == f.key && t.kind == f.kind)
            .is_some_and(|t| {
                let has = |key: &str| t.columns.iter().any(|c| c.key == key);
                f.columns.iter().all(|c| !c.required || has(&c.key))
            })
    })
}

/// The invoice as XML, or everything that stands in the way.
pub fn to_xml(values: &Value) -> Result<String, Vec<Problem>> {
    let mut found = problems(&invoice(), values);
    let draft = Draft::read(values, &mut found);
    if found.is_empty() {
        Ok(draft.write())
    } else {
        Err(found)
    }
}

/// VAT category of EN 16931 (`S`, `E`, `AE`) and the rate in hundredths of a
/// percent.
type Rate = (&'static str, i64);

struct Row<'a> {
    description: &'a str,
    unit: &'static str,
    quantity: f64,
    price: f64,
    net_cents: i64,
    rate: Rate,
}

struct Draft<'a> {
    values: &'a Value,
    rows: Vec<Row<'a>>,
    /// Net and VAT in cents per rate.
    taxes: BTreeMap<Rate, (i64, i64)>,
    gross_cents: i64,
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn number(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or_default()
}

#[allow(clippy::cast_possible_truncation)] // invoice amounts, far below 2^53 cents
fn hundredths(n: f64) -> i64 {
    (n * 100.0).round() as i64
}

fn money(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", cents.abs() / 100, cents.abs() % 100)
}

fn compact(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_uppercase()
}

fn category(rate: f64, exemption: Option<&str>) -> Rate {
    if rate != 0.0 {
        return ("S", hundredths(rate));
    }
    let reason = exemption.unwrap_or_default().to_lowercase();
    if reason.contains("steuerschuldnerschaft") || reason.contains("reverse charge") {
        return ("AE", 0);
    }
    ("E", 0)
}

impl<'a> Draft<'a> {
    fn read(values: &'a Value, found: &mut Vec<Problem>) -> Self {
        let exemption = text(values, "vat_exemption");
        let rows: Vec<Row> = values
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|r| Row {
                description: text(r, "description").unwrap_or_default(),
                unit: unit_code(text(r, "unit").unwrap_or_default()),
                quantity: number(r, "quantity"),
                price: number(r, "unit_price"),
                net_cents: hundredths(number(r, "total")),
                rate: category(number(r, "vat_rate"), exemption),
            })
            .collect();
        let mut taxes: BTreeMap<Rate, (i64, i64)> = BTreeMap::new();
        for row in &rows {
            taxes.entry(row.rate).or_default().0 += row.net_cents;
        }
        for ((_, rate), (net, vat)) in &mut taxes {
            let exact = *net * *rate;
            *vat = (exact.abs() + 5_000) / 10_000 * exact.signum();
        }
        let draft = Self {
            values,
            rows,
            taxes,
            gross_cents: hundredths(number(values, "gross_total")),
        };
        draft.check(found);
        draft
    }

    fn get(&self, key: &str) -> Option<&'a str> {
        text(self.values, key)
    }

    fn net_cents(&self) -> i64 {
        self.rows.iter().map(|r| r.net_cents).sum()
    }

    fn vat_cents(&self) -> i64 {
        self.taxes.values().map(|(_, vat)| vat).sum()
    }

    /// What the standard asks for beyond "present and of the right type".
    fn check(&self, found: &mut Vec<Problem>) {
        let mut add = |path: &str, message: String| {
            // The first problem of a field says enough.
            if !found.iter().any(|p| p.path == path) {
                found.push(Problem {
                    path: path.into(),
                    message,
                });
            }
        };
        let is_code =
            |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_uppercase());
        for (key, len, example) in [
            ("currency", 3, "EUR"),
            ("seller_country", 2, "DE"),
            ("buyer_country", 2, "DE"),
        ] {
            if self.get(key).is_some_and(|v| !is_code(v, len)) {
                add(
                    key,
                    format!("needs the {len}-letter code, for example {example}"),
                );
            }
        }
        for key in ["seller_email", "buyer_email"] {
            if self.get(key).is_some_and(|v| !is_email(v)) {
                add(key, "not an e-mail address".into());
            }
        }
        if self.get("iban").is_some_and(|v| !is_iban(&compact(v))) {
            add("iban", "not a valid IBAN, a digit is probably wrong".into());
        }
        let digits = |s: &str| s.bytes().filter(u8::is_ascii_digit).count();
        if self.get("seller_phone").is_some_and(|v| digits(v) < 3) {
            add("seller_phone", "not a phone number".into());
        }
        if self.get("seller_vat_id").is_none() && self.get("seller_tax_number").is_none() {
            add("seller_vat_id", "needed, or the tax number".into());
        }
        if self.get("due_date").is_none() && self.get("payment_terms").is_none() {
            add("due_date", "needed, or the payment terms".into());
        }
        if self.taxes.keys().any(|(c, _)| *c == "E") && self.get("vat_exemption").is_none() {
            add("vat_exemption", "needed because a row has no VAT".into());
        }
        if self.taxes.keys().any(|(c, _)| *c == "AE") {
            for key in ["seller_vat_id", "buyer_vat_id"] {
                if self.get(key).is_none() {
                    add(key, "needed when the buyer owes the VAT".into());
                }
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            if row.price < 0.0 {
                add(
                    &format!("items.{i}.unit_price"),
                    "cannot be negative; make the quantity negative instead".into(),
                );
            }
        }
        if self.gross_cents < 0 {
            add("gross_total", "credit notes are not supported yet".into());
        }
        let calculated = self.net_cents() + self.vat_cents();
        if (calculated - self.gross_cents).abs() > MAX_ROUNDING_CENTS {
            add(
                "gross_total",
                format!("the rows and their VAT add up to {}", money(calculated)),
            );
        }
    }

    fn write(&self) -> String {
        let mut x = Xml::new();
        x.raw(
            "<Invoice xmlns=\"urn:oasis:names:specification:ubl:schema:xsd:Invoice-2\" \
             xmlns:cac=\"urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2\" \
             xmlns:cbc=\"urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2\">\n",
        );
        x.leaf("cbc:CustomizationID", CUSTOMIZATION);
        x.leaf("cbc:ProfileID", PROFILE);
        x.maybe("cbc:ID", self.get("invoice_number"));
        x.maybe("cbc:IssueDate", self.get("invoice_date"));
        x.maybe("cbc:DueDate", self.get("due_date"));
        x.leaf("cbc:InvoiceTypeCode", "380");
        x.maybe("cbc:Note", self.get("note"));
        x.leaf("cbc:DocumentCurrencyCode", self.currency());
        x.maybe("cbc:BuyerReference", self.get("buyer_reference"));
        if let Some(order) = self.get("order_number") {
            x.node("cac:OrderReference", |x| x.leaf("cbc:ID", order));
        }
        x.node("cac:AccountingSupplierParty", |x| self.party(x, "seller"));
        x.node("cac:AccountingCustomerParty", |x| self.party(x, "buyer"));
        if let Some(date) = self.get("delivery_date") {
            x.node("cac:Delivery", |x| x.leaf("cbc:ActualDeliveryDate", date));
        }
        self.payment(&mut x);
        self.totals(&mut x);
        for (i, row) in self.rows.iter().enumerate() {
            self.line(&mut x, i, row);
        }
        x.raw("</Invoice>\n");
        x.out
    }

    fn currency(&self) -> &'a str {
        self.get("currency").unwrap_or_default()
    }

    fn party(&self, x: &mut Xml, who: &str) {
        let get = |part: &str| self.get(&format!("{who}_{part}"));
        let vat_id = get("vat_id").map(compact);
        let tax_number = get("tax_number");
        x.node("cac:Party", |x| {
            if let Some(email) = get("email") {
                x.with("cbc:EndpointID", "schemeID", "EM", email);
            }
            // The standard wants the seller identified; without a VAT ID the
            // tax number is what identifies them.
            if let (None, Some(number)) = (&vat_id, tax_number) {
                x.node("cac:PartyIdentification", |x| x.leaf("cbc:ID", number));
            }
            x.node("cac:PostalAddress", |x| {
                x.maybe("cbc:StreetName", get("street"));
                x.maybe("cbc:CityName", get("city"));
                x.maybe("cbc:PostalZone", get("postcode"));
                x.node("cac:Country", |x| {
                    x.maybe("cbc:IdentificationCode", get("country"));
                });
            });
            for (id, scheme) in [(vat_id.as_deref(), "VAT"), (tax_number, "FC")] {
                let Some(id) = id else { continue };
                x.node("cac:PartyTaxScheme", |x| {
                    x.leaf("cbc:CompanyID", id);
                    x.node("cac:TaxScheme", |x| x.leaf("cbc:ID", scheme));
                });
            }
            x.node("cac:PartyLegalEntity", |x| {
                x.maybe("cbc:RegistrationName", get("name"));
            });
            if let Some(contact) = get("contact") {
                x.node("cac:Contact", |x| {
                    x.leaf("cbc:Name", contact);
                    x.maybe("cbc:Telephone", get("phone"));
                    x.maybe("cbc:ElectronicMail", get("email"));
                });
            }
        });
    }

    fn payment(&self, x: &mut Xml) {
        x.node("cac:PaymentMeans", |x| {
            // 58: SEPA credit transfer
            x.leaf("cbc:PaymentMeansCode", "58");
            x.maybe("cbc:PaymentID", self.get("invoice_number"));
            x.node("cac:PayeeFinancialAccount", |x| {
                x.leaf("cbc:ID", &compact(self.get("iban").unwrap_or_default()));
                if let Some(bic) = self.get("bic") {
                    x.node("cac:FinancialInstitutionBranch", |x| {
                        x.leaf("cbc:ID", &compact(bic));
                    });
                }
            });
        });
        if let Some(terms) = self.get("payment_terms") {
            // `#` starts the standard's own discount notation.
            x.node("cac:PaymentTerms", |x| {
                x.leaf("cbc:Note", &terms.replace('#', ""));
            });
        }
    }

    fn totals(&self, x: &mut Xml) {
        let currency = self.currency();
        let amount = |x: &mut Xml, tag: &str, cents: i64| {
            x.with(tag, "currencyID", currency, &money(cents));
        };
        x.node("cac:TaxTotal", |x| {
            amount(x, "cbc:TaxAmount", self.vat_cents());
            for (rate, (net, vat)) in &self.taxes {
                x.node("cac:TaxSubtotal", |x| {
                    amount(x, "cbc:TaxableAmount", *net);
                    amount(x, "cbc:TaxAmount", *vat);
                    x.node("cac:TaxCategory", |x| {
                        x.leaf("cbc:ID", rate.0);
                        x.leaf("cbc:Percent", &money(rate.1));
                        if rate.0 != "S" {
                            x.maybe("cbc:TaxExemptionReason", self.get("vat_exemption"));
                        }
                        x.node("cac:TaxScheme", |x| x.leaf("cbc:ID", "VAT"));
                    });
                });
            }
        });
        let (net, vat) = (self.net_cents(), self.vat_cents());
        x.node("cac:LegalMonetaryTotal", |x| {
            amount(x, "cbc:LineExtensionAmount", net);
            amount(x, "cbc:TaxExclusiveAmount", net);
            amount(x, "cbc:TaxInclusiveAmount", net + vat);
            let rounding = self.gross_cents - net - vat;
            if rounding != 0 {
                amount(x, "cbc:PayableRoundingAmount", rounding);
            }
            amount(x, "cbc:PayableAmount", self.gross_cents);
        });
    }

    fn line(&self, x: &mut Xml, i: usize, row: &Row) {
        let currency = self.currency();
        x.node("cac:InvoiceLine", |x| {
            x.leaf("cbc:ID", &(i + 1).to_string());
            let quantity = row.quantity.to_string();
            x.with("cbc:InvoicedQuantity", "unitCode", row.unit, &quantity);
            let net = money(row.net_cents);
            x.with("cbc:LineExtensionAmount", "currencyID", currency, &net);
            x.node("cac:Item", |x| {
                x.leaf("cbc:Name", row.description);
                x.node("cac:ClassifiedTaxCategory", |x| {
                    x.leaf("cbc:ID", row.rate.0);
                    x.leaf("cbc:Percent", &money(row.rate.1));
                    x.node("cac:TaxScheme", |x| x.leaf("cbc:ID", "VAT"));
                });
            });
            x.node("cac:Price", |x| {
                let price = row.price.to_string();
                x.with("cbc:PriceAmount", "currencyID", currency, &price);
            });
        });
    }
}

/// UN/ECE Recommendation 20 code for a unit as written; `C62` ("one") says
/// nothing wrong about the ones not listed.
fn unit_code(unit: &str) -> &'static str {
    match unit.trim_end_matches('.').to_lowercase().as_str() {
        "stk" | "stck" | "stück" | "st" | "pcs" | "piece" | "pieces" => "H87",
        "std" | "stunde" | "stunden" | "h" | "hour" | "hours" => "HUR",
        "min" | "minuten" => "MIN",
        "tag" | "tage" | "day" | "days" => "DAY",
        "monat" | "monate" | "month" | "months" => "MON",
        "jahr" | "jahre" | "year" => "ANN",
        "kg" => "KGM",
        "g" => "GRM",
        "t" => "TNE",
        "m" | "lfm" => "MTR",
        "km" => "KMT",
        "m²" | "m2" | "qm" => "MTK",
        "m³" | "m3" | "cbm" => "MTQ",
        "l" | "liter" => "LTR",
        "kwh" => "KWH",
        "pauschal" | "pausch" | "psch" | "pauschale" => "LS",
        _ => "C62",
    }
}

fn is_email(s: &str) -> bool {
    let Some((user, host)) = s.split_once('@') else {
        return false;
    };
    user.chars().count() >= 2
        && host.len() >= 2
        && !host.contains('@')
        && !s.chars().any(char::is_whitespace)
        && !host.starts_with('.')
        && !s.ends_with('.')
}

/// ISO 13616: length and check digits.
fn is_iban(iban: &str) -> bool {
    let is_shaped = (15..=34).contains(&iban.len())
        && iban.bytes().all(|b| b.is_ascii_alphanumeric())
        && iban.bytes().take(2).all(|b| b.is_ascii_uppercase())
        && (!iban.starts_with("DE") || iban.len() == 22);
    if !is_shaped {
        return false;
    }
    let (head, tail) = iban.split_at(4);
    tail.chars()
        .chain(head.chars())
        .filter_map(|c| c.to_digit(36))
        .fold(0, |rest, d| (rest * if d > 9 { 100 } else { 10 } + d) % 97)
        == 1
}

/// Just enough XML: nested elements, text, one attribute.
struct Xml {
    out: String,
    depth: usize,
}

impl Xml {
    fn new() -> Self {
        Self {
            out: "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".into(),
            depth: 1,
        }
    }

    fn raw(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn line(&mut self, s: &str) {
        self.out.push_str(&"  ".repeat(self.depth));
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn node(&mut self, tag: &str, content: impl FnOnce(&mut Self)) {
        self.line(&format!("<{tag}>"));
        self.depth += 1;
        content(self);
        self.depth -= 1;
        self.line(&format!("</{tag}>"));
    }

    fn leaf(&mut self, tag: &str, text: &str) {
        self.line(&format!("<{tag}>{}</{tag}>", escape(text)));
    }

    fn maybe(&mut self, tag: &str, text: Option<&str>) {
        if let Some(text) = text {
            self.leaf(tag, text);
        }
    }

    fn with(&mut self, tag: &str, attribute: &str, value: &str, text: &str) {
        self.line(&format!(
            "<{tag} {attribute}=\"{}\">{}</{tag}>",
            escape(value),
            escape(text)
        ));
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\t' => out.push(c),
            // XML 1.0 has no way to write these.
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[path = "xrechnung_tests.rs"]
mod tests;
