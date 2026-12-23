import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import type { DocField, DocTemplateBody, FieldKind } from "../../lib/doc-models";
import { humanize } from "../../lib/errors";
import { useConfirm } from "../../lib/use-confirm";
import { keyFrom } from "./values";

const KINDS: [FieldKind, string][] = [
  ["text", "Text"],
  ["number", "Number"],
  ["date", "Date"],
  ["yes_no", "Yes / no"],
  ["rows", "Table"],
];

type Props = {
  initial: DocTemplateBody;
  isNew: boolean;
  /** The fields it starts with keep their names in the JSON when relabelled:
   *  values are stored, and an XRechnung is written, by those names. */
  hasFixedKeys: boolean;
  onSave: (body: DocTemplateBody) => Promise<void>;
  onCancel: () => void;
};

/** Which fields to read. The same thing can be edited as JSON. */
export function TemplateEditor({ initial, isNew, hasFixedKeys, onSave, onCancel }: Props) {
  const [body, setBody] = useState(initial);
  const [json, setJson] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [isBusy, setIsBusy] = useState(false);
  const id = useId();
  const confirm = useConfirm();
  const cancel = async () => {
    const isChanged = json !== null || body !== initial;
    if (
      !isChanged ||
      (await confirm({
        title: "Discard your changes?",
        body: <p>The template stays as it was.</p>,
        confirmLabel: "Discard",
        tone: "danger",
      }))
    ) {
      onCancel();
    }
  };

  /** The template on screen, whichever way it is shown. */
  const current = (): DocTemplateBody =>
    json === null ? body : (JSON.parse(json) as DocTemplateBody);

  const attempt = async (work: () => void | Promise<void>) => {
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(humanize(e));
    }
  };

  const toggleJson = () =>
    attempt(() => {
      if (json === null) return setJson(JSON.stringify(body, null, 2));
      const parsed = current();
      if (!Array.isArray(parsed.fields)) throw new Error("The template needs a list of fields.");
      setBody(parsed);
      setJson(null);
    });

  const save = () =>
    attempt(async () => {
      setIsBusy(true);
      try {
        await onSave(current());
      } finally {
        setIsBusy(false);
      }
    });

  return (
    <div className="card templateeditor">
      <header className="card__head">
        <h2>{isNew ? "New template" : "Edit template"}</h2>
        <button type="button" className="btn btn--sm card__sub" onClick={toggleJson}>
          {json === null ? "Edit as JSON" : "Back to the fields"}
        </button>
      </header>

      {json !== null ? (
        <div className="jsoneditor">
          <label htmlFor={`${id}-json`}>Template as JSON</label>
          <textarea
            id={`${id}-json`}
            spellCheck={false}
            value={json}
            onChange={(e) => setJson(e.target.value)}
          />
        </div>
      ) : (
        <>
          <div className="field">
            <span>
              <label htmlFor={`${id}-name`}>Name</label>
            </span>
            <input
              id={`${id}-name`}
              value={body.name}
              onChange={(e) => setBody({ ...body, name: e.target.value })}
            />
          </div>
          <div className="field">
            <span>
              <label htmlFor={`${id}-instruction`}>What kind of document is it?</label>
              <HelpHint area="documents" setting="instruction" describes={`${id}-instruction`} />
            </span>
            <textarea
              id={`${id}-instruction`}
              rows={3}
              value={body.instruction}
              onChange={(e) => setBody({ ...body, instruction: e.target.value })}
            />
          </div>
          <h3>
            Fields <HelpHint area="documents" setting="fields" />
          </h3>
          <FieldList
            fields={body.fields}
            fixed={hasFixedKeys ? initial.fields : []}
            onChange={(fields) => setBody({ ...body, fields })} />
        </>
      )}

      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}
      <div className="templateeditor__foot">
        {!isNew && (
          <p className="muted">
            Every change clears the models’ test results. After a new field, or a new name in the
            JSON or kind for one, the documents have to be confirmed again.
          </p>
        )}
        <button type="button" className="btn" onClick={cancel}>
          Cancel
        </button>
        <button type="button" className="btn btn--primary" disabled={isBusy} onClick={save}>
          Save template
        </button>
      </div>
    </div>
  );
}

function FieldList({
  fields,
  fixed,
  onChange,
  isNested = false,
}: {
  fields: DocField[];
  /** Fields whose key only changes by hand. */
  fixed: DocField[];
  onChange: (fields: DocField[]) => void;
  isNested?: boolean;
}) {
  const replace = (i: number, field: DocField) =>
    onChange(fields.map((f, j) => (j === i ? field : f)));
  const add = () => {
    const key = keyFrom("new field", fields.map((f) => f.key));
    onChange([...fields, { key, label: "New field", kind: "text", required: false, hint: "" }]);
  };
  const move = (i: number) => {
    const next = [...fields];
    [next[i - 1], next[i]] = [next[i], next[i - 1]];
    onChange(next);
  };

  return (
    <div className="fieldlist" data-nested={isNested}>
      <ul>
        {fields.map((f, i) => (
          <li key={i}>
            <FieldRow
              field={f}
              isFixed={fixed.some((x) => x.key === f.key)}
              taken={fields.filter((_, j) => j !== i).map((x) => x.key)}
              kinds={isNested ? KINDS.filter(([k]) => k !== "rows") : KINDS}
              onChange={(next) => replace(i, next)}
            />
            <button
              type="button"
              className="doclist__act"
              aria-label={`Move ${f.label} up`}
              disabled={i === 0}
              onClick={() => move(i)}
            >
              ↑
            </button>
            <button
              type="button"
              className="doclist__act"
              aria-label={`Remove ${f.label}`}
              onClick={() => onChange(fields.filter((_, j) => j !== i))}
            >
              ×
            </button>
            {f.kind === "rows" && (
              <FieldList
                isNested
                fields={f.columns ?? []}
                fixed={fixed.find((x) => x.key === f.key)?.columns ?? []}
                onChange={(columns) => replace(i, { ...f, columns })}
              />
            )}
          </li>
        ))}
      </ul>
      <button type="button" className="btn btn--sm" onClick={add}>
        {isNested ? "Add column" : "Add field"}
      </button>
    </div>
  );
}

function FieldRow({
  field,
  isFixed,
  taken,
  kinds,
  onChange,
}: {
  field: DocField;
  isFixed: boolean;
  taken: string[];
  kinds: [FieldKind, string][];
  onChange: (field: DocField) => void;
}) {
  /** A key nobody has changed by hand follows the label. */
  const isOwnKey = isFixed || field.key !== keyFrom(field.label, taken);
  const rename = (label: string) =>
    onChange({ ...field, label, key: isOwnKey ? field.key : keyFrom(label, taken) });
  const setKind = (kind: FieldKind) => {
    const columns: DocField[] | undefined =
      kind === "rows"
        ? (field.columns ?? [
            { key: "description", label: "Description", kind: "text", required: true, hint: "" },
          ])
        : undefined;
    onChange({ ...field, kind, columns });
  };

  return (
    <div className="fieldrow">
      <input
        aria-label="Label"
        placeholder="Label"
        value={field.label}
        onChange={(e) => rename(e.target.value)}
      />
      <input
        className="fieldrow__key"
        aria-label={`Name of ${field.label} in the JSON`}
        value={field.key}
        spellCheck={false}
        onChange={(e) => onChange({ ...field, key: e.target.value })}
      />
      <select
        aria-label={`Kind of ${field.label}`}
        value={field.kind}
        onChange={(e) => setKind(e.target.value as FieldKind)}
      >
        {kinds.map(([kind, label]) => (
          <option key={kind} value={kind}>
            {label}
          </option>
        ))}
      </select>
      <label className="fieldrow__required">
        <input
          type="checkbox"
          checked={field.required}
          onChange={(e) => onChange({ ...field, required: e.target.checked })}
        />
        required
      </label>
      <input
        className="fieldrow__hint"
        aria-label={`Hint for ${field.label}`}
        placeholder="Hint for the model, for example what it is called on the document"
        value={field.hint}
        onChange={(e) => onChange({ ...field, hint: e.target.value })}
      />
    </div>
  );
}
