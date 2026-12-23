import { useId, useState, type ReactNode } from "react";
import { HelpHint } from "../../components/HelpHint";
import { Meter } from "../../components/Meter";
import {
  cancelJob,
  downloadJobOutput,
  jobOutputUrl,
  type Job,
  type UpscaleParams,
} from "../../lib/ipc";
import { isFinished, paramsOf, promptOf, upscaleSummary } from "./studio-params";
import type { Studio } from "./use-studio";

type Props = {
  studio: Studio;
  kind: "image" | "video";
  /** Fills the stage while there is nothing to show yet. */
  empty: ReactNode;
  /** What a render in progress says when ComfyUI names no step of its own. */
  waitingText?: string | null;
  /** A second line under it, about how long this takes. */
  patience?: ReactNode;
  /** The `<dt>/<dd>` rows of a render (an upscale has its own). */
  details: (job: Job) => ReactNode;
  /** Extra buttons for a finished render. */
  actions?: (job: Job) => ReactNode;
};

/** The stage: the selected job's output or state, what can be done with it,
 *  and -- on demand -- what it was made with. */
export function JobResult({ studio, kind, empty, waitingText, patience, details, actions }: Props) {
  const upscaleId = useId();
  const detailsId = useId();
  const [hasDetails, setHasDetails] = useState(false);
  const job = studio.selected;
  if (!job) return empty;

  const isUpscale = job.job_type === "upscale";
  const isRunning = !isFinished(job);
  const isCompleted = job.state === "completed";
  const live = studio.progress?.job_id === job.id ? studio.progress : null;
  const step = live?.node ? `${live.node}…` : (waitingText ?? `${job.state}…`);

  return (
    <div className="result">
      {kind === "image" && isCompleted && studio.port !== null && (
        // The picture again, blurred, so its colours reach the stage's edges.
        <img className="result__glow" src={jobOutputUrl(studio.port, job.id)} alt="" />
      )}
      <div className="result__canvas" data-state={job.state}>
        <Canvas job={job} kind={kind} port={studio.port}>
          {isUpscale ? "upscaling…" : step}
          {patience && <span className="muted">{patience}</span>}
        </Canvas>
      </div>
      {isRunning && live?.steps_total != null && (
        <Meter label="Rendering" value={live.step ?? 0} max={live.steps_total} unit="steps" />
      )}
      <dl id={detailsId} className="result__meta" hidden={!hasDetails}>
        {isUpscale ? <UpscaleDetails job={job} /> : details(job)}
      </dl>
      <div className="result__actions">
        <button
          type="button"
          className="btn btn--sm"
          aria-expanded={hasDetails}
          aria-controls={detailsId}
          onClick={() => setHasDetails(!hasDetails)}
        >
          Details
        </button>
        {isCompleted && !isUpscale && (
          <>
            <button
              id={upscaleId}
              type="button"
              className="btn btn--sm"
              onClick={() => void studio.upscale(job.id)}
            >
              Upscale
            </button>
            <HelpHint area="upscale" setting="upscale" describes={upscaleId} />
            {actions?.(job)}
          </>
        )}
        {isCompleted && (
          <button type="button" className="btn btn--sm" onClick={() => downloadJobOutput(job)}>
            Download
          </button>
        )}
        {job.state === "failed" && (
          <button type="button" className="btn btn--sm" onClick={() => void studio.retry(job)}>
            Try again
          </button>
        )}
        {isRunning ? (
          <button
            type="button"
            className="btn btn--sm btn--stop"
            onClick={() => void cancelJob(job.id)}
          >
            Stop
          </button>
        ) : (
          <button
            type="button"
            className="btn btn--sm btn--stop"
            onClick={() => void studio.remove(job.id)}
          >
            Delete
          </button>
        )}
      </div>
    </div>
  );
}

function Canvas({
  job,
  kind,
  port,
  children,
}: {
  job: Job;
  kind: "image" | "video";
  port: number | null;
  /** Shown while the job is still on its way. */
  children: ReactNode;
}) {
  switch (job.state) {
    case "failed":
      return <span className="result__err">{job.error_text ?? "generation failed"}</span>;
    case "blocked":
      return (
        <span className="result__err">{job.error_text ?? "not enough VRAM free right now"}</span>
      );
    case "cancelled":
      return <span className="muted">cancelled</span>;
    case "completed":
      if (port === null) return null;
      return kind === "video" ? (
        <video src={jobOutputUrl(port, job.id)} controls preload="metadata" playsInline />
      ) : (
        <img src={jobOutputUrl(port, job.id)} alt={promptOf(job) || "generated image"} />
      );
    default:
      return <span className="result__spin">{children}</span>;
  }
}

function UpscaleDetails({ job }: { job: Job }) {
  const params = paramsOf<UpscaleParams>(job);
  return (
    <>
      <dt>Upscaled from</dt>
      <dd className="numeric">{params.source ?? "—"}</dd>
      <dt>
        RTX Video Super Resolution <HelpHint area="upscale" setting="factor" />
      </dt>
      <dd className="numeric">{upscaleSummary(params)}</dd>
    </>
  );
}

/** One row of the details list; nothing at all when there is no value. */
export function Detail({
  label,
  isNumeric = false,
  children,
}: {
  label: string;
  isNumeric?: boolean;
  children?: ReactNode;
}) {
  if (children == null || children === "") return null;
  return (
    <>
      <dt>{label}</dt>
      <dd className={isNumeric ? "numeric" : undefined}>{children}</dd>
    </>
  );
}

export function SeedDetail({ seed, onReuse }: { seed?: number | null; onReuse: (s: string) => void }) {
  if (seed == null) return null;
  return (
    <Detail label="Seed" isNumeric>
      {seed}{" "}
      <button type="button" className="btn btn--sm" onClick={() => onReuse(String(seed))}>
        reuse
      </button>
    </Detail>
  );
}
