import { useId, useState } from "react";
import type { DocField, FieldKind, JsonObject, JsonValue } from "../../lib/doc-models";
import { emptyRow, fromText, rowsOf, toText, withValue } from "./values";

export type Focused = { kind: FieldKind; value: JsonValue | undefined };

type Props = {
  fields: DocField[];
  values: JsonObject;
  /** Message by path, as the core names them. */
  problems: Map<string, string>;
  onFocus: (focused: Focused) => void;
  onChange: (values: JsonObject) => void;
};

export function FieldForm({ fields, values, problems, onFocus, onChange }: Props) {
  return (
    <div className="fieldform">
      {fields.map((f) =>
        f.kind === "rows" ? (
          <RowsField
            key={f.key}
            field={f}
            values={values}
            problems={problems}
            onFocus={onFocus}
            onChange={onChange}
          />
        ) : (
          <SingleField
            key={f.key}
            field={f}
            value={values[f.key]}
            problem={problems.get(f.key)}
            onFocus={onFocus}
            onChange={(v) => onChange(withValue(values, f.key, v))}
          />
        ),
      )}
    </div>
  );
}

function SingleField({
  field,
  value,
  problem,
  onFocus,
  onChange,
}: {
  field: DocField;
  value: JsonValue | undefined;
  problem: string | undefined;
  onFocus: (focused: Focused) => void;
  onChange: (value: JsonValue) => void;
}) {
  const id = useId();
  return (
    <div className="fieldform__row" data-problem={problem !== undefined}>
      <label htmlFor={id}>
        {field.label}
        {field.required && <span aria-hidden="true"> *</span>}
      </label>
      <ValueInput
        id={id}
        kind={field.kind}
        value={value}
        problemId={problem ? `${id}-p` : undefined}
        onFocus={onFocus}
        onChange={onChange}
      />
      {problem && (
        <span id={`${id}-p`} className="fieldform__problem">
          {problem}
        </span>
      )}
    </div>
  );
}

/** Keeps what is typed to itself and hands it on when the user leaves. */
function ValueInput({
  id,
  label,
  kind,
  value,
  problemId,
  onFocus,
  onChange,
}: {
  id?: string;
  label?: string;
  kind: FieldKind;
  value: JsonValue | undefined;
  problemId?: string;
  onFocus: (focused: Focused) => void;
  onChange: (value: JsonValue) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const shared = {
    id,
    "aria-label": label,
    "aria-describedby": problemId,
    "aria-invalid": problemId !== undefined,
  };
  if (kind === "yes_no") {
    return (
      <select
        {...shared}
        value={toText(value)}
        onChange={(e) => onChange(fromText(kind, e.target.value))}
      >
        <option value="">not stated</option>
        <option value="true">yes</option>
        <option value="false">no</option>
      </select>
    );
  }
  const commit = () => {
    if (draft === null) return;
    setDraft(null);
    const next = fromText(kind, draft);
    if (next !== (value ?? null)) onChange(next);
  };
  return (
    <input
      {...shared}
      type="text"
      inputMode={kind === "number" ? "decimal" : undefined}
      placeholder={kind === "date" ? "YYYY-MM-DD" : undefined}
      value={draft ?? toText(value)}
      onFocus={() => onFocus({ kind, value })}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") setDraft(null);
      }}
    />
  );
}

function RowsField({
  field,
  values,
  problems,
  onFocus,
  onChange,
}: Omit<Props, "fields"> & { field: DocField }) {
  const rows = rowsOf(values[field.key]);
  const columns = field.columns ?? [];
  const setRows = (next: JsonObject[]) => onChange({ ...values, [field.key]: next });
  const own = problems.get(field.key);
  const inCells = rows.flatMap((_, row) =>
    columns.flatMap((c) => {
      const message = problems.get(`${field.key}.${row}.${c.key}`);
      return message ? [`Row ${row + 1}, ${c.label}: ${message}`] : [];
    }),
  );
  return (
    <fieldset className="fieldform__table">
      <legend>{field.label}</legend>
      <div className="fieldform__scroll">
        <table>
          <thead>
            <tr>
              {columns.map((c) => (
                <th key={c.key} scope="col">
                  {c.label}
                </th>
              ))}
              <td />
            </tr>
          </thead>
          <tbody>
            {rows.map((row, i) => (
              <tr key={i}>
                {columns.map((c) => (
                  <td key={c.key} data-kind={c.kind}>
                    <ValueInput
                      label={`${c.label}, row ${i + 1}`}
                      kind={c.kind}
                      value={row[c.key]}
                      problemId={
                        problems.has(`${field.key}.${i}.${c.key}`) ? `${field.key}-problems` : undefined
                      }
                      onFocus={onFocus}
                      onChange={(v) =>
                        onChange(withValue(values, field.key, v, { row: i, column: c.key }))
                      }
                    />
                  </td>
                ))}
                <td>
                  <button
                    type="button"
                    className="doclist__act"
                    aria-label={`Remove row ${i + 1}`}
                    onClick={() => setRows(rows.filter((_, j) => j !== i))}
                  >
                    ×
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {(own !== undefined || inCells.length > 0) && (
        <ul id={`${field.key}-problems`} className="fieldform__problem">
          {own && <li>{own}</li>}
          {inCells.map((text) => (
            <li key={text}>{text}</li>
          ))}
        </ul>
      )}
      <button
        type="button"
        className="btn btn--sm"
        onClick={() => setRows([...rows, emptyRow(field)])}
      >
        Add row
      </button>
    </fieldset>
  );
}
