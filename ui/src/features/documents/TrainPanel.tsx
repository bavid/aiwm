import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import {
  startDocJob,
  type DocOverview,
  type DocScore,
  type DocTemplate,
} from "../../lib/doc-models";
import { useDocScores } from "../../lib/hooks";
import type { Job } from "../../lib/ipc";
import { formatGB, formatGiB } from "../../lib/units";
import { JobProgressLine } from "./JobProgressLine";
import { ModelSelect } from "./ModelSelect";

type Props = {
  template: DocTemplate;
  overview: DocOverview;
  job: Job | null;
  isBusy: boolean;
  run: (start: () => Promise<unknown>) => Promise<void>;
};

/** Train on the confirmed documents, and see which model reads best. */
export function TrainPanel({ template, overview, job, isBusy, run }: Props) {
  const [baseId, setBaseId] = useState(overview.bases[0]?.id ?? "");
  const [testModel, setTestModel] = useState("");
  const { data: scores } = useDocScores(template.id);
  const baseSelect = useId();
  const testSelect = useId();
  const base = overview.bases.find((b) => b.id === baseId);
  const confirmed = template.verified_for_training + template.verified_for_testing;
  const missing = overview.min_verified - confirmed;
  const isEnough = missing <= 0;

  return (
    <div className="trainpanel">
      <div className="trainpanel__train">
        <h2>Your own model</h2>
        <p className="trainpanel__count">
          <strong>{confirmed}</strong>
          <span>
            confirmed document{confirmed === 1 ? "" : "s"}
            <br />
            {template.verified_for_training} to learn from, {template.verified_for_testing} kept for
            testing
          </span>
        </p>
        <div className="field">
          <span>
            <label htmlFor={baseSelect}>Start from</label>
            <HelpHint area="documents" setting="base-model" describes={baseSelect} />
          </span>
          <select id={baseSelect} value={baseId} onChange={(e) => setBaseId(e.target.value)}>
            {overview.bases.map((b) => (
              <option key={b.id} value={b.id}>
                {b.name} (needs {formatGiB(b.vram_mb, 0)} of video memory)
              </option>
            ))}
          </select>
        </div>
        {base && base.missing_bytes > 0 && (
          <p className="muted">
            Downloads {formatGB(base.missing_bytes)} from Hugging Face before the first training.
          </p>
        )}
        <button
          type="button"
          className="btn btn--primary"
          disabled={!isEnough || !overview.is_trainer_ready || !base || isBusy}
          onClick={() => run(() => startDocJob(template.id, { kind: "train", base: baseId }))}
        >
          Train
        </button>
        {!isEnough && (
          <p className="muted">
            Confirm {missing} more document{missing === 1 ? "" : "s"} to train.
          </p>
        )}
        {!overview.is_trainer_ready && (
          <p className="muted">Set up the trainer first: Train, then Training.</p>
        )}
        {job?.job_type === "document_train" && <JobProgressLine job={job} />}
      </div>

      <div className="trainpanel__scores">
        <h2>
          Which model reads best <HelpHint area="documents" setting="test" />
        </h2>
        <ScoreTable scores={scores ?? []} />
        <div className="trainpanel__test">
          <div className="field">
            <span>
              <label htmlFor={testSelect}>Test a model</label>
            </span>
            <ModelSelect
              id={testSelect}
              templateId={template.id}
              value={testModel}
              onChange={setTestModel}
            />
          </div>
          <button
            type="button"
            className="btn"
            disabled={!testModel || template.verified_for_testing === 0 || isBusy}
            onClick={() => run(() => startDocJob(template.id, { kind: "test", model_id: testModel }))}
          >
            Test
          </button>
        </div>
        {template.verified_for_testing === 0 && (
          <p className="muted">Confirm a document marked “for testing” first.</p>
        )}
        {job?.job_type === "document_test" && <JobProgressLine job={job} />}
      </div>
    </div>
  );
}

function ScoreTable({ scores }: { scores: DocScore[] }) {
  if (scores.length === 0) {
    return <p className="muted">No model tested yet. A trained one is tested by itself.</p>;
  }
  return (
    <ul className="scores">
      {scores.map((s) => {
        const percent = s.fields_total > 0 ? (100 * s.fields_right) / s.fields_total : 0;
        return (
          <li key={s.model_id}>
            <span className="scores__name">{s.model_name}</span>
            <strong>{percent.toFixed(1)} %</strong>
            <meter min={0} max={100} value={percent} aria-label={`Fields right, ${s.model_name}`} />
            <span className="muted">
              {s.docs_right} of {s.docs_total} documents without a mistake
            </span>
          </li>
        );
      })}
    </ul>
  );
}
