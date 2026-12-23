import { useEffect, useRef, useState } from "react";
import {
  docItem,
  docXRechnung,
  saveDocValues,
  type DocItemDetail,
  type DocTemplateBody,
  type JsonObject,
} from "../../lib/doc-models";
import { humanize } from "../../lib/errors";
import { isInBrowser, saveText } from "../../lib/transport";
import { FieldForm, type Focused } from "./FieldForm";
import { JsonEditor } from "./JsonEditor";
import { marked, spellings } from "./values";

type Props = {
  itemId: string | null;
  template: DocTemplateBody;
  /** Changes when a job has read this document. */
  readState: string;
  /** A running job is about to fill in its values. */
  isAwaitingModel: boolean;
  /** JSON being typed and not applied yet. Kept outside, so that looking at
   *  another document does not lose it. */
  jsonDraft: string | null;
  onJsonDraft: (draft: string | null) => void;
  onSaved: () => void;
};

/** One document: its text on the left, what was read out of it on the right.
 *  The field you are in is marked in the text. */
export function DocumentReview({
  itemId,
  template,
  readState,
  isAwaitingModel,
  jsonDraft,
  onJsonDraft,
  onSaved,
}: Props) {
  const [item, setItem] = useState<DocItemDetail | null>(null);
  const [values, setValues] = useState<JsonObject>({});
  const [view, setView] = useState<"fields" | "json">(jsonDraft === null ? "fields" : "json");
  const [focused, setFocused] = useState<Focused | null>(null);
  const [message, setMessage] = useState<{ isError: boolean; text: string } | null>(null);
  /** Saves run one after the other, so an older one never wins. */
  const queue = useRef<Promise<boolean>>(Promise.resolve(true));
  const saves = useRef(0);

  // Again whenever a job has read this document. An answer older than what
  // the user has changed since is not taken.
  useEffect(() => {
    if (!itemId) return;
    let isCurrent = true;
    let savesBefore = 0;
    const load = async () => {
      await queue.current;
      savesBefore = saves.current;
      return docItem(itemId);
    };
    load().then(
      (found) => {
        if (!isCurrent || !found || saves.current !== savesBefore) return;
        setItem(found);
        setValues(found.values);
      },
      (e: unknown) => isCurrent && setMessage({ isError: true, text: humanize(e) }),
    );
    return () => {
      isCurrent = false;
    };
  }, [itemId, readState]);

  if (!itemId) {
    return (
      <div className="docreview docreview--none">
        <p>Choose a document to check what was read out of it.</p>
      </div>
    );
  }
  if (!item) {
    return (
      <div className="docreview docreview--none">
        {message ? <p className="error-text">{message.text}</p> : <p className="muted">Loading…</p>}
      </div>
    );
  }

  const save = (next: JsonObject, isVerified: boolean) => {
    setValues(next);
    setMessage(null);
    const mine = ++saves.current;
    queue.current = queue.current.then(async () => {
      try {
        const saved = await saveDocValues(itemId, next, isVerified);
        if (saved) setItem(saved);
        if (saved && mine === saves.current) setValues(saved.values);
        if (isVerified) setMessage({ isError: false, text: "Confirmed." });
        onSaved();
        return true;
      } catch (e) {
        setMessage({ isError: true, text: `Not saved, press Confirm to try again. ${humanize(e)}` });
        return false;
      }
    });
  };

  const exportXml = async () => {
    // Says itself why the last change could not be saved.
    if (!(await queue.current)) return;
    setMessage(null);
    try {
      const file = await docXRechnung(itemId);
      if (!file) return;
      if (isInBrowser()) saveText(file.xml, file.file_name);
      setMessage({ isError: false, text: `Saved as ${isInBrowser() ? file.file_name : file.path}` });
    } catch (e) {
      setMessage({ isError: true, text: humanize(e) });
    }
  };

  const problems = new Map(item.problems_found.map((p) => [p.path, p.message]));
  const count = item.problems_found.length;
  const isLocked = isAwaitingModel || jsonDraft !== null;
  const hint = isAwaitingModel
    ? "The model is reading this document"
    : jsonDraft !== null
      ? "Apply or undo your changes to the JSON first"
      : count > 0
        ? `${count} thing${count === 1 ? "" : "s"} to check, marked at the field`
        : "Nothing stands out";

  return (
    <div className="docreview">
      <div className="docreview__head">
        <h2>{item.file_name}</h2>
        <span className="docreview__state" data-state={item.verified_at ? "ok" : "warn"}>
          {item.verified_at ? "Confirmed" : "Not confirmed yet"}
        </span>
        <div className="docreview__views" role="group" aria-label="View">
          <button
            type="button"
            className="chip"
            aria-pressed={view === "fields"}
            disabled={jsonDraft !== null}
            onClick={() => setView("fields")}
          >
            Fields
          </button>
          <button
            type="button"
            className="chip"
            aria-pressed={view === "json"}
            onClick={() => setView("json")}
          >
            JSON
          </button>
        </div>
      </div>
      <div className="docreview__panes">
        <DocumentText text={item.text} focused={focused} />
        <div className="docreview__values">
          {view === "fields" ? (
            <fieldset className="docreview__form" disabled={isAwaitingModel} aria-label="Values">
              <FieldForm
                fields={template.fields}
                values={values}
                problems={problems}
                onFocus={setFocused}
                onChange={(next) => save(next, false)}
              />
            </fieldset>
          ) : (
            <JsonEditor
              values={values}
              problems={item.problems_found}
              draft={jsonDraft}
              onDraft={onJsonDraft}
              isDisabled={isAwaitingModel}
              onApply={(v) => save(v, false)}
            />
          )}
        </div>
      </div>
      <div className="docreview__foot">
        <span className={message?.isError ? "error-text" : "muted"} role="status">
          {message?.text ?? hint}
        </span>
        {item.can_export && (
          <button
            type="button"
            className="btn"
            disabled={isLocked || !item.verified_at}
            title={item.verified_at ? undefined : "Confirm the document first"}
            onClick={exportXml}
          >
            Save as XRechnung
          </button>
        )}
        <button
          type="button"
          className="btn btn--primary"
          disabled={isLocked}
          onClick={() => save(values, true)}
        >
          {item.verified_at ? "Confirm again" : "Confirm"}
        </button>
      </div>
    </div>
  );
}

function DocumentText({ text, focused }: { text: string; focused: Focused | null }) {
  const box = useRef<HTMLPreElement>(null);
  const parts = marked(text, focused ? spellings(focused.kind, focused.value) : []);

  useEffect(() => {
    const pane = box.current;
    const hit = pane?.querySelector("mark");
    if (!pane || !hit) return;
    // Not scrollIntoView: that would move the page under the typing user too.
    pane.scrollTop = hit.offsetTop - pane.clientHeight / 2;
  }, [focused]);

  return (
    // Focusable, so that the keyboard can scroll it.
    // eslint-disable-next-line jsx-a11y/no-noninteractive-tabindex
    <pre ref={box} className="docreview__text" tabIndex={0} aria-label="Text of the document">
      {parts.map((p, i) => (p.isHit ? <mark key={i}>{p.text}</mark> : p.text))}
    </pre>
  );
}
