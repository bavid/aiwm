import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { browseForFiles } from "../../lib/browse";
import {
  addDocItems,
  deleteDocItem,
  startDocJob,
  type DocItem,
  type DocsAdded,
} from "../../lib/doc-models";
import type { Job } from "../../lib/ipc";
import { useConfirm } from "../../lib/use-confirm";
import { JobProgressLine } from "./JobProgressLine";
import { ModelSelect } from "./ModelSelect";

const PDFS = { name: "PDF documents", extensions: ["pdf"] };

type Props = {
  templateId: string;
  items: DocItem[] | null;
  error: string | null;
  refetch: () => void;
  job: Job | null;
  /** A job of this template runs or is being started. */
  isBusy: boolean;
  openId: string | null;
  onOpen: (id: string | null) => void;
  run: (start: () => Promise<unknown>) => Promise<void>;
};

export function DocumentList({
  templateId,
  items,
  error,
  refetch,
  job,
  isBusy,
  openId,
  onOpen,
  run,
}: Props) {
  const [modelId, setModelId] = useState("");
  const [isAdding, setIsAdding] = useState(false);
  const [skipped, setSkipped] = useState<DocsAdded["skipped"]>([]);
  const confirm = useConfirm();
  const modelSelectId = useId();
  const list = items ?? [];
  const unread = list.filter((i) => !i.is_read && !i.verified_at);
  const isReading = job?.job_type === "document_read";

  const add = () =>
    run(async () => {
      const paths = await browseForFiles(PDFS);
      if (paths.length === 0) return;
      setIsAdding(true);
      try {
        const result = await addDocItems(templateId, paths);
        setSkipped(result.skipped);
        refetch();
      } finally {
        setIsAdding(false);
      }
    });

  const read = (ids: string[]) =>
    run(() => startDocJob(templateId, { kind: "read", model_id: modelId, item_ids: ids }));

  const readAgain = async (item: DocItem) => {
    const isSure =
      !item.is_edited ||
      (await confirm({
        title: `Read “${item.file_name}” again?`,
        body: <p>What the model reads replaces the values you have corrected.</p>,
        confirmLabel: "Read again",
      }));
    if (isSure) await read([item.id]);
  };

  const remove = (item: DocItem) =>
    confirm({
      title: `Remove “${item.file_name}”?`,
      body: <p>Its text and values are deleted from AIWM. The PDF file itself stays.</p>,
      confirmLabel: "Remove",
      tone: "danger",
      action: () => deleteDocItem(item.id),
    }).then((isDone) => {
      if (!isDone) return;
      if (openId === item.id) onOpen(null);
      refetch();
    });

  return (
    <div className="doclist">
      <div className="doclist__head">
        <h2>PDFs</h2>
        <button type="button" className="btn btn--sm" onClick={add} disabled={isAdding}>
          {isAdding ? "Reading files…" : "Add PDFs"}
        </button>
      </div>

      <div className="field">
        <span>
          <label htmlFor={modelSelectId}>Read with</label>
          <HelpHint area="documents" setting="read-with" describes={modelSelectId} />
        </span>
        <ModelSelect id={modelSelectId} templateId={templateId} value={modelId} onChange={setModelId} />
      </div>
      <button
        type="button"
        className="btn btn--primary"
        disabled={!modelId || unread.length === 0 || isBusy}
        onClick={() => read(unread.map((i) => i.id))}
      >
        {unread.length === 0 ? "Nothing new to read" : `Read ${unread.length} new`}
      </button>
      {isReading && <JobProgressLine job={job} />}

      {error && <p className="error-text">{error}</p>}
      {skipped.length > 0 && (
        <div className="doclist__skipped" role="status">
          <strong>Not added</strong>
          <ul>
            {skipped.map((s) => (
              <li key={`${s.file_name}-${s.reason}`}>
                {s.file_name}: {s.reason}
              </li>
            ))}
          </ul>
        </div>
      )}

      {list.length === 0 && items && <p className="muted">No documents yet. Add some PDFs.</p>}
      <ul className="doclist__items">
        {list.map((item) => (
          <li key={item.id} data-open={item.id === openId}>
            <button
              type="button"
              className="doclist__item"
              aria-current={item.id === openId}
              onClick={() => onOpen(item.id)}
            >
              <span className="doclist__name">{item.file_name}</span>
              <State item={item} />
            </button>
            {!item.verified_at && item.is_read && (
              <button
                type="button"
                className="doclist__act"
                title="Read again with the chosen model"
                aria-label={`Read ${item.file_name} again`}
                disabled={!modelId || isBusy}
                onClick={() => readAgain(item)}
              >
                ↻
              </button>
            )}
            <button
              type="button"
              className="doclist__act"
              aria-label={`Remove ${item.file_name}`}
              onClick={() => remove(item)}
            >
              ×
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

function State({ item }: { item: DocItem }) {
  const use = item.for_testing ? " · for testing" : "";
  if (item.verified_at) return <span data-state="ok">Confirmed{use}</span>;
  if (item.error) return <span data-state="bad">Not read: {item.error}</span>;
  if (!item.is_read) return <span>New{use}</span>;
  const problems = item.problems === 1 ? "1 thing to check" : `${item.problems} things to check`;
  return <span data-state="warn">{item.problems > 0 ? problems : `To confirm${use}`}</span>;
}
