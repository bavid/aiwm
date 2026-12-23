import type { Job, JobState, UpscaleParams } from "../../lib/ipc";

const FINISHED: JobState[] = ["completed", "failed", "cancelled"];

export const isFinished = (job: Job): boolean => FINISHED.includes(job.state);

/** A job's `params` as the shape its type implies. Every field stays optional:
 *  the row may come from an older version. */
export function paramsOf<T>(job: Job): Partial<T> {
  return job.params && typeof job.params === "object" ? (job.params as Partial<T>) : {};
}

export function promptOf(job: Job): string {
  const { prompt } = paramsOf<{ prompt: unknown }>(job);
  return typeof prompt === "string" ? prompt : "";
}

/** The seed typed into the form; `undefined` (= random) when blank. */
export function parseSeed(text: string): number | undefined {
  const seed = Number(text);
  return text.trim() !== "" && Number.isFinite(seed) && seed >= 0 ? Math.floor(seed) : undefined;
}

/** Adds a phrase to a prompt, comma-separated. */
export const appendPhrase = (prompt: string, phrase: string): string =>
  prompt.trim() ? `${prompt.trim()}, ${phrase}` : phrase;

/** Rounds to the nearest multiple of `step`, inside `min`..`max`. */
export const snapTo = (n: number, step: number, min: number, max: number): number =>
  Math.min(max, Math.max(min, Math.round(n / step) * step));

export function upscaleSummary(p: Partial<UpscaleParams>): string {
  const resize =
    p.resize_mode === "dimensions" && p.width && p.height
      ? `${p.width}×${p.height}`
      : `${(p.scale ?? 2).toFixed(2)}×`;
  return `${resize} · ${p.quality ?? "ULTRA"} quality`;
}

/** An image to work from: a finished render, or a file. A file wins. */
export type SourceImage = { jobId: string | null; path: string };

export const NO_SOURCE: SourceImage = { jobId: null, path: "" };

/** What a job's params take as its source; `""` when there is none. */
export const sourceRef = ({ jobId, path }: SourceImage): string => path.trim() || (jobId ?? "");

/** Guidance within what the model family takes; an emptied field is the minimum. */
export const clampCfg = (cfg: number, max: number): number => Math.min(max, Math.max(1, cfg));
