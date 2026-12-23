import { useId, useState } from "react";
import type { DocProblem, JsonObject } from "../../lib/doc-models";

type Props = {
  values: JsonObject;
  problems: DocProblem[];
  /** What is typed and not applied yet. */
  draft: string | null;
  onDraft: (draft: string | null) => void;
  isDisabled: boolean;
  onApply: (values: JsonObject) => void;
};

/** The values as they are stored and trained on. */
export function JsonEditor({ values, problems, draft, onDraft, isDisabled, onApply }: Props) {
  const id = useId();
  const [error, setError] = useState<string | null>(null);
  const text = draft ?? JSON.stringify(values, null, 2);

  const apply = () => {
    try {
      const parsed: unknown = JSON.parse(text);
      if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
        setError("This has to be one object in { }.");
        return;
      }
      setError(null);
      onDraft(null);
      onApply(parsed as JsonObject);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <div className="jsoneditor">
      <label htmlFor={id}>Values as JSON</label>
      <textarea
        id={id}
        spellCheck={false}
        disabled={isDisabled}
        value={text}
        aria-invalid={error !== null}
        onChange={(e) => onDraft(e.target.value)}
      />
      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}
      {problems.length > 0 && (
        <ul className="fieldform__problem">
          {problems.map((p) => (
            <li key={`${p.path}-${p.message}`}>
              <code>{p.path}</code> {p.message}
            </li>
          ))}
        </ul>
      )}
      <div className="jsoneditor__buttons">
        <button type="button" className="btn btn--sm" disabled={draft === null} onClick={apply}>
          Apply
        </button>
        <button
          type="button"
          className="btn btn--sm"
          disabled={draft === null}
          onClick={() => {
            onDraft(null);
            setError(null);
          }}
        >
          Undo changes
        </button>
      </div>
      <p className="muted">Fields the template does not know are dropped, missing ones become null.</p>
    </div>
  );
}
