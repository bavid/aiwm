-- Document models: templates that say what to read out of a document, the
-- documents with their (confirmed) values, and how well models did on them.
CREATE TABLE doc_templates (
    id         TEXT PRIMARY KEY,
    -- docmodel::Template as JSON
    body_json  TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE doc_items (
    id          TEXT PRIMARY KEY,
    template_id TEXT NOT NULL REFERENCES doc_templates(id) ON DELETE CASCADE,
    file_name   TEXT NOT NULL,
    text        TEXT NOT NULL,
    -- The same document twice would let training see what testing asks.
    text_sha256 TEXT NOT NULL,
    values_json TEXT,
    -- Name of the model the values came from; NULL when typed by hand.
    read_by     TEXT,
    error       TEXT,
    -- Never trained on, so that a score says something.
    for_testing INTEGER NOT NULL,
    verified_at TEXT,
    -- When the user last changed the values; NULL while they are a model's.
    edited_at   TEXT,
    created_at  TEXT NOT NULL,
    UNIQUE (template_id, text_sha256)
);

-- Which side of the split a text is on. Outlives the document, so that one
-- removed and added again cannot move from training to testing.
CREATE TABLE doc_splits (
    template_id TEXT NOT NULL REFERENCES doc_templates(id) ON DELETE CASCADE,
    text_sha256 TEXT NOT NULL,
    for_testing INTEGER NOT NULL,
    PRIMARY KEY (template_id, text_sha256)
);

CREATE TABLE doc_scores (
    template_id  TEXT NOT NULL REFERENCES doc_templates(id) ON DELETE CASCADE,
    model_id     TEXT NOT NULL REFERENCES models(id) ON DELETE CASCADE,
    fields_right INTEGER NOT NULL,
    fields_total INTEGER NOT NULL,
    docs_right   INTEGER NOT NULL,
    docs_total   INTEGER NOT NULL,
    created_at   TEXT NOT NULL,
    PRIMARY KEY (template_id, model_id)
);
