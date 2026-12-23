import type { HelpSetting, HelpTopic } from "./types.ts";

/** Documents page: templates, reading, confirming, training, XRechnung. */

const TEMPLATE_SETTINGS: readonly HelpSetting[] = [
  {
    key: "instruction",
    label: "What kind of document is it?",
    what: "One or two sentences the model gets before the fields: what the document is and what to look out for.",
    why: "\"The seller wrote it and gets the money\" keeps a model from swapping seller and buyer.",
    effect: "Goes into the prompt for reading, testing and training alike.",
    benefit: "Fewer mix-ups, without any training.",
    pitfalls: "A trained model has learnt the wording it was trained with. Train again after changing it.",
  },
  {
    key: "fields",
    label: "Fields",
    what: "What to read: a label, the name in the JSON, the kind (text, number, date, yes / no, table), whether it must be there, and a hint for the model.",
    why: "The model can only answer in this shape: llama.cpp holds it to the fields and their kinds. What the document does not state comes back empty.",
    effect: "Every document of the template is read into these fields. A required field that is empty is pointed out.",
    benefit: "The same JSON for every document, ready for another program.",
    pitfalls: "Put the word the document uses into the hint, for example \"Rechnungsnummer\". A table cannot hold another table.",
  },
];

const READ_SETTINGS: readonly HelpSetting[] = [
  {
    key: "read-with",
    label: "Read with",
    what: "The language model from your library that fills the fields.",
    why: "Models differ a lot here; the one with the best test result on this template is chosen for you.",
    effect: "Documents you have confirmed are never read again or overwritten.",
    benefit: "Start with a larger general model, switch to your own once it is trained.",
    pitfalls: "Prompt, document and answer together have to fit into 8192 tokens, about four to six pages.",
  },
];

const TRAIN_SETTINGS: readonly HelpSetting[] = [
  {
    key: "base-model",
    label: "Start from",
    what: "The small language model that learns from your confirmed documents.",
    why: "Training adapts an existing model instead of making one from nothing; that is why few documents are enough.",
    effect: "Its files are downloaded once. The result is a new model in the library, about as large as the base, and it is tested right away.",
    benefit: "A small model that knows your documents can beat a much larger general one, and is faster.",
    pitfalls: "Uses the trainer from the Training page and has the graphics card to itself while it runs.",
    measured: "2026-12-23, 32 made-up invoices to learn from, 8 others to test: Qwen3 1.7B took 2 minutes and went from 77 % to 99.5 % of the fields right, Qwen3 4B took 4 minutes and reached 99.7 %. Both used about 5 GB of video memory. Real invoices vary more, so expect less.",
  },
  {
    key: "test",
    label: "Test a model",
    what: "Lets a model read the documents kept for testing and compares every field with what you confirmed.",
    why: "Every fifth document is kept out of training. Only documents a model has never seen show whether it learnt to read or just learnt them by heart.",
    effect: "The share of fields it got right appears in the list, with the number of documents without a single mistake.",
    benefit: "You see whether training was worth it before you rely on the model.",
    pitfalls: "With one or two test documents the number says little.",
  },
];

export const DOCUMENTS_TOPICS: readonly HelpTopic[] = [
  {
    id: "overview",
    area: "documents",
    title: "PDF in, JSON out",
    summary: "Read the same fields out of many documents of one kind, on this computer only.",
    body: [
      {
        kind: "steps",
        items: [
          "Make a template: the built-in one for invoices, or your own fields.",
          "Add PDFs and let a language model from your library read them.",
          "Open a document, compare the fields with its text, correct them and confirm.",
          "From ten confirmed documents on, train a model of your own and let it read the next ones.",
        ],
      },
      {
        kind: "p",
        text: "AIWM reads the text inside a PDF. A scan holds only a picture and is refused with that reason. At most 50 pages and 30 MB per PDF.",
      },
    ],
  },
  {
    id: "templates",
    area: "documents",
    title: "Templates",
    summary: "A template says which fields to read. It can also be edited, copied and shared as JSON.",
    body: [
      {
        kind: "p",
        text: "Changing a template clears the test results. After a new field, or a new JSON name or kind for one, the documents have to be confirmed again, because nobody has checked that field yet. Their values stay.",
      },
    ],
    settings: TEMPLATE_SETTINGS,
  },
  {
    id: "confirming",
    area: "documents",
    title: "Reading and confirming",
    summary: "The field you are in is marked in the text of the document.",
    body: [
      {
        kind: "list",
        items: [
          "Things to check: a required field is empty, a value has the wrong kind, or the sums of an invoice do not add up.",
          "Numbers and dates can be typed the German way, 1.234,56 and 31.12.2026. A number that could mean two things, like 12.500, is not guessed: write 12500 or 12,50.",
          "The JSON view shows the same values as text, for larger corrections or for copying.",
          "Confirm only what you have compared: training takes your word for it.",
        ],
      },
    ],
    settings: READ_SETTINGS,
  },
  {
    id: "training",
    area: "documents",
    title: "Training your own model",
    summary: "Teaches a small model your documents, from ten confirmed ones on.",
    body: [
      {
        kind: "p",
        text: "The trained model is an ordinary one in the library: you can delete it there, and other programs can use its GGUF file.",
      },
    ],
    settings: TRAIN_SETTINGS,
  },
  {
    id: "xrechnung",
    area: "documents",
    title: "XRechnung",
    summary: "Writes a document of the invoice template as an XRechnung (UBL).",
    body: [
      {
        kind: "p",
        text: "The button is there when the template has the fields an XRechnung needs. The document has to be confirmed first. What is missing or does not add up is named instead of written.",
      },
      {
        kind: "p",
        text: "AIWM does not run the official check itself. Look at the values and check the file with a validator before you send it: you answer for the invoice, not the model.",
      },
    ],
  },
];
