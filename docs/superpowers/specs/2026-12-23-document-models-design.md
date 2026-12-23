# Document models: teach a model to read your documents

Status: built autonomously on the user's mandate of 2026-12-23. The calls marked
"my call" were not discussed.

## What it is for

Put in a PDF invoice, get an XRechnung out. More generally: turn one kind of
document into JSON with fields you define, check the result, and train a small
local model on the documents you corrected, so that it gets your kind of
document right without help.

The user asked for: a JSON template, a JSON editor to verify and correct what
was read, and training one's own model from that. Everything stays on the
machine, which matters for invoices.

## Approaches

1. **Model writes the XML directly.** Short to build, but a model invents tags
   and sums, and an invoice must be exact. Rejected.
2. **Model fills a JSON template, code writes the XML.** The template becomes a
   JSON Schema that llama.cpp enforces while generating, so the answer always
   has the right shape. Code checks the sums and writes the XRechnung. Works
   without any training, and every corrected document is training data. Chosen.
3. **Vision model reads the page picture.** Handles scans, but needs a bigger
   model and more memory for training. Later; the design leaves room for it
   (a document then has pictures instead of text).

## Flow

1. **Template**: a name, an instruction, and fields (name, type, what it means,
   required). Types: text, number, date, yes/no, list of rows with their own
   fields. "Invoice (XRechnung)" is built in and can be copied.
2. **Documents**: drop PDFs. The text is read out of the PDF with its layout
   kept. A PDF without text (a scan) is refused with that reason.
3. **Read**: a job runs the document's text through a chat model with the
   template's schema. The answer becomes the document's draft.
4. **Check**: the PDF on one side, the fields on the other, as a form or as raw
   JSON. Problems (missing, not a date, sums that do not add up) stand next to
   the field. "Correct" marks the document as verified.
5. **Export**: JSON, and for the invoice template the XRechnung file. It is
   refused while a mandatory field is missing, with the field named.
6. **Train**: from 10 verified documents. Every fifth is held back and never
   trained on; it is used to measure the result. The outcome shows how many
   fields were right before and after, and the model is added to the library.

## Parts

- `core/src/docmodel/`: `template.rs` (fields, schema, prompt), `check.rs`
  (value checks, scoring), `xrechnung.rs` (UBL 2.1 writer), `pdf.rs`, `train.rs`.
- Tables `doc_templates`, `doc_items`. Values are stored as JSON text.
- Job types `document_read` (llama.cpp) and `document_train`.
- Training: QLoRA with `transformers` + `peft` in the trainer's existing Python
  environment, run by one script the core ships. The result is written as a
  GGUF adapter and started with `llama-server --lora` on top of the base GGUF
  (my call: no second copy of a multi-GB model per training).
- Base for training: Qwen3 1.7B and 4B, Apache 2.0, both fit 16 GB easily
  (my call). Reading without training works with any chat model.
- UI: a "Documents" section under Train.

## Rules that must hold

- The prompt used for training and for reading comes from one function. If they
  differ, training is worthless.
- Held-back documents are chosen by a hash of their id, so adding documents
  never moves one from the test side to the training side.
- The accuracy shown is measured on held-back documents only, by exact match
  per field after normalising numbers, dates and spaces.
- Code never fills in a missing legal field by guessing.

## Not in this version

Scans and photos, ZUGFeRD (XML inside the PDF), several document kinds in one
file, sending invoices anywhere.
