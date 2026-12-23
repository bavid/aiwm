import { useState } from "react";
import { docProgress } from "../../lib/doc-models";
import { humanize } from "../../lib/errors";
import { cancelJob, type Job } from "../../lib/ipc";

const PHASE = {
  downloading: "Downloading the base model",
  training: "Training",
  writing: "Writing the model",
  reading: "Reading",
} as const;

/** What a document job is doing, how far it is, and a way to stop it. */
export function JobProgressLine({ job }: { job: Job }) {
  const [error, setError] = useState<string | null>(null);
  const progress = job.state === "running" ? docProgress(job) : null;
  const text = progress
    ? `${PHASE[progress.phase]}${amount(progress)}`
    : job.state === "blocked"
      ? (job.error_text ?? "Waiting for the graphics card")
      : "Getting ready…";
  return (
    <div className="docprogress">
      <span role="status">{text}</span>
      {progress && progress.of > 0 ? (
        <progress value={progress.done} max={progress.of} aria-label={PHASE[progress.phase]} />
      ) : (
        <progress aria-label="Working" />
      )}
      <button
        type="button"
        className="btn btn--sm btn--stop"
        onClick={() => {
          setError(null);
          cancelJob(job.id).catch((e: unknown) => setError(humanize(e)));
        }}
      >
        Stop
      </button>
      {error && <span className="error-text">{error}</span>}
    </div>
  );
}

function amount({ phase, done, of }: { phase: keyof typeof PHASE; done: number; of: number }) {
  if (of === 0) return "…";
  if (phase === "downloading") return `: ${(done / 1000).toFixed(1)} of ${(of / 1000).toFixed(1)} GB`;
  if (phase === "training") return `: step ${done} of ${of}`;
  return `: ${done} of ${of}`;
}
