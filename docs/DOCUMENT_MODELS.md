# Document models

The Documents page reads one kind of document into JSON with fields you define,
lets you check and correct the result, and trains a small model on your
corrections. Everything runs on this computer.

## How it works

| Step | What happens | Code (`core/src/`) |
|---|---|---|
| Template | Fields with a kind, a hint and "required"; editable as JSON | `docmodel/template.rs` |
| Add PDFs | The text is read line by line, table rows stay together. Scans are refused | `docmodel/pdf.rs` |
| Read | llama.cpp is held to the template's JSON Schema; what is not stated is `null` | `docmodel/run.rs` |
| Check | Empty required fields, wrong kinds, sums that do not add up | `docmodel/check.rs` |
| Test | Every fifth document is never trained on; a model's fields are compared with the confirmed ones | `docmodel/score.rs` |
| Train | LoRA on a small base model with the trainer's Python; the result is an ordinary GGUF model in the library | `docmodel/train.rs`, `train.py` |
| XRechnung | UBL 2.1, only from the fields of the invoice template | `docmodel/xrechnung.rs` |

Reading, testing and training are jobs (`document_read`, `document_test`,
`document_train`) in the normal queue, so they share the graphics card with
everything else. The stored text and values are in the database; the PDF files
are not copied.

Training writes no adapter: the trained weights replace the matching ones in a
copy of the official Q8_0 file. That needs no extra converter and gives a model
every GGUF program can load.

The PDF reader runs in a process of its own with a time and memory limit: a
crafted file can only end that one, not AIWM.

## Measured

RTX 4080 SUPER, 2026-12-23, made-up German invoices: 32 to learn from, 8 kept
for testing (394 fields).

| Model | Fields right | Documents without a mistake | Training | Video memory |
|---|---|---|---|---|
| Qwen3 1.7B, untrained | 303 (76.9 %) | 0 of 8 | | |
| Qwen3 1.7B, trained | 392 (99.5 %) | 7 of 8 | 2 min | 4.8 GB |
| Qwen3 4B, trained | 393 (99.7 %) | 7 of 8 | 4 min | 5.1 GB |

The invoices came from one generator, so the test ones resemble those learnt
from. Real invoices vary more; expect less, and test on your own.

All 40 written XRechnungen passed the KoSIT validator 1.6.3.

## Checking an XRechnung

AIWM names what is missing or does not add up, but it does not run the official
rules. The free [KoSIT validator](https://github.com/itplr-kosit/validator) with
the [XRechnung configuration](https://github.com/itplr-kosit/validator-configuration-xrechnung)
does:

```
java -jar validator-1.6.3-standalone.jar -s scenarios.xml -r <configuration folder> invoice.xml
```

To check the writer itself after a change, let the ignored test write its
samples into an empty folder and run the validator on them:

```powershell
$env:AIWM_XRECHNUNG_OUT = "C:\some\empty\folder"
cargo test -p aiwm-core --lib write_samples -- --ignored
```

## Limits

- No scans: there is no text recognition yet.
- 50 pages and 30 MB per PDF; prompt, document and answer share 8192 tokens.
- XRechnung: 0 % VAT only with a stated reason or as reverse charge, no
  discounts or surcharges on the whole invoice, no corrections of earlier ones.
- The person who sends the invoice is responsible for it, not the model.
