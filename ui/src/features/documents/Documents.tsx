import { useCallback, useState } from "react";
import { humanize } from "../../lib/errors";
import { useDocItems, useDocOverview, useJobs } from "../../lib/hooks";
import type { Job } from "../../lib/ipc";
import {
  activeDocJob,
  createDocTemplate,
  deleteDocTemplate,
  updateDocTemplate,
  type DocOverview,
  type DocTemplate,
  type DocTemplateBody,
} from "../../lib/doc-models";
import { useConfirm } from "../../lib/use-confirm";
import { DocumentList } from "./DocumentList";
import { DocumentReview } from "./DocumentReview";
import { TemplateEditor } from "./TemplateEditor";
import { TrainPanel } from "./TrainPanel";
import "./documents.css";

const BLANK: DocTemplateBody = {
  name: "",
  instruction: "",
  fields: [{ key: "title", label: "Title", kind: "text", required: true, hint: "" }],
};

/** JSON typed but not applied, by document. */
type JsonDrafts = Record<string, string | null>;

type Editing = {
  id: string | null;
  body: DocTemplateBody;
};

/** Turn one kind of document into JSON, correct it, and train a small model
 *  on the corrections. */
export function Documents() {
  const { data: overview, error, refetch } = useDocOverview();
  const [chosenId, setChosenId] = useState<string | null>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [jsonDrafts, setJsonDrafts] = useState<JsonDrafts>({});
  const setJsonDraft = useCallback((id: string, draft: string | null) => {
    setJsonDrafts((drafts) => ({ ...drafts, [id]: draft }));
  }, []);

  if (!overview) {
    return error ? <p className="error-text">{error}</p> : <p className="muted">Loading…</p>;
  }
  const chosen = overview.templates.find((t) => t.id === chosenId) ?? overview.templates[0] ?? null;

  const save = async (body: DocTemplateBody) => {
    const saved = editing?.id
      ? await updateDocTemplate(editing.id, body)
      : await createDocTemplate(body);
    setChosenId(saved?.id ?? null);
    setEditing(null);
    refetch();
  };

  return (
    <section className="documents">
      <h1>Documents</h1>
      <p className="documents__lead">
        PDF in, JSON out. Correct what the model reads, then train your own on it. Nothing leaves
        this computer.
      </p>
      {/* Not while a template is edited: a click would throw the changes away. */}
      {!editing && (
        <TemplateBar
          overview={overview}
          chosen={chosen}
          onChoose={setChosenId}
          onEdit={setEditing}
          onChanged={refetch}
        />
      )}
      {editing && (
        <TemplateEditor
          initial={editing.body}
          isNew={editing.id === null}
          hasFixedKeys={editing.body !== BLANK}
          onSave={save}
          onCancel={() => setEditing(null)}
        />
      )}
      {!editing && chosen && (
        <Workspace
          key={chosen.id}
          template={chosen}
          overview={overview}
          jsonDrafts={jsonDrafts}
          onJsonDraft={setJsonDraft}
          onChanged={refetch}
        />
      )}
      {!editing && !chosen && <Start invoice={overview.invoice} onEdit={setEditing} />}
    </section>
  );
}

function TemplateBar({
  overview,
  chosen,
  onChoose,
  onEdit,
  onChanged,
}: {
  overview: DocOverview;
  chosen: DocTemplate | null;
  onChoose: (id: string) => void;
  onEdit: (editing: Editing) => void;
  onChanged: () => void;
}) {
  const confirm = useConfirm();
  if (!chosen) return null;

  const remove = () =>
    confirm({
      title: `Delete “${chosen.template.name}”?`,
      body: (
        <p>
          Its {chosen.documents} document(s) with everything you confirmed are deleted from AIWM and
          cannot be brought back. Your PDF files and models trained from it stay.
        </p>
      ),
      confirmLabel: "Delete",
      tone: "danger",
      action: () => deleteDocTemplate(chosen.id),
    }).then((isDone) => {
      if (isDone) onChanged();
    });

  return (
    <div className="documents__bar">
      <div className="documents__templates" role="group" aria-label="Template">
        {overview.templates.map((t) => (
          <button
            key={t.id}
            type="button"
            className="chip"
            aria-pressed={t.id === chosen.id}
            onClick={() => onChoose(t.id)}
          >
            {t.template.name}
          </button>
        ))}
      </div>
      <button
        type="button"
        className="btn btn--sm"
        onClick={() => onEdit({ id: chosen.id, body: chosen.template })}
      >
        Edit template
      </button>
      <button type="button" className="btn btn--sm" onClick={() => onEdit({ id: null, body: BLANK })}>
        New template
      </button>
      <button
        type="button"
        className="btn btn--sm"
        onClick={() => onEdit({ id: null, body: overview.invoice })}
      >
        New from invoice
      </button>
      <button type="button" className="btn btn--sm btn--stop" onClick={remove}>
        Delete
      </button>
    </div>
  );
}

function Start({
  invoice,
  onEdit,
}: {
  invoice: DocTemplateBody;
  onEdit: (editing: Editing) => void;
}) {
  return (
    <div className="documents__start">
      <ol>
        <li>
          <strong>Template</strong> Say which fields you want out of the document.
        </li>
        <li>
          <strong>Read</strong> Add PDFs; a language model from your library fills the fields.
        </li>
        <li>
          <strong>Confirm</strong> Correct them next to the text of the document.
        </li>
        <li>
          <strong>Train</strong> From ten confirmed documents on, make a small model of your own.
        </li>
      </ol>
      <div className="documents__startbuttons">
        <button
          type="button"
          className="btn btn--primary"
          onClick={() => onEdit({ id: null, body: invoice })}
        >
          Start with invoices (XRechnung)
        </button>
        <button type="button" className="btn" onClick={() => onEdit({ id: null, body: BLANK })}>
          Start with an empty template
        </button>
      </div>
    </div>
  );
}

const readIds = (job: Job): string[] =>
  (job.params as { item_ids?: string[] } | null)?.item_ids ?? [];

function Workspace({
  template,
  overview,
  jsonDrafts,
  onJsonDraft,
  onChanged,
}: {
  template: DocTemplate;
  overview: DocOverview;
  jsonDrafts: JsonDrafts;
  onJsonDraft: (id: string, draft: string | null) => void;
  onChanged: () => void;
}) {
  const [openId, setOpenId] = useState<string | null>(null);
  const { data: jobs, refetch: refetchJobs } = useJobs();
  const { data: items, error: itemsError, refetch: refetchItems } = useDocItems(template.id);
  const [error, setError] = useState<string | null>(null);
  /** From the click until the new job is in the list. */
  const [isStarting, setIsStarting] = useState(false);
  const job = activeDocJob(jobs ?? [], template.id);
  const open = items?.find((i) => i.id === openId) ?? null;
  const reading = job?.job_type === "document_read" ? readIds(job) : [];
  const isBusy = job !== null || isStarting;
  /** Runs `start`, shows why it failed, and picks up the new state at once. */
  const run = async (start: () => Promise<unknown>) => {
    setError(null);
    setIsStarting(true);
    try {
      await start();
    } catch (e) {
      setError(humanize(e));
    }
    onChanged();
    refetchItems();
    await refetchJobs();
    setIsStarting(false);
  };

  return (
    <>
      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}
      <div className="documents__work">
        <DocumentList
          templateId={template.id}
          items={items}
          error={itemsError}
          refetch={refetchItems}
          job={job}
          isBusy={isBusy}
          openId={openId}
          onOpen={setOpenId}
          run={run}
        />
        <DocumentReview
          key={openId ?? "none"}
          itemId={openId}
          template={template.template}
          readState={open ? `${open.is_read}|${open.read_by}|${open.is_edited}|${open.error}|${job?.id}` : ""}
          isAwaitingModel={
            open !== null && !open.is_read && !open.error && reading.includes(open.id)
          }
          jsonDraft={(openId && jsonDrafts[openId]) ?? null}
          onJsonDraft={(draft) => openId && onJsonDraft(openId, draft)}
          onSaved={() => {
            onChanged();
            refetchItems();
          }}
        />
      </div>
      <TrainPanel template={template} overview={overview} job={job} isBusy={isBusy} run={run} />
    </>
  );
}
