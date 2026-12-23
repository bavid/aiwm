import {
  assistantKindOf,
  personaOf,
  type Job,
  type JobEvent,
  type JobState,
  type PersonaMark,
} from "../../lib/ipc";
import { promptOf } from "../studio/studio-params";

type TurnKind = "text" | "image" | "video";

export type Turn = {
  jobId: string;
  kind: TurnKind;
  prompt: string;
  answer: string;
  state: JobState;
  model: string | null;
  stats: string | null;
  error: string | null;
  /** Which persona answered, from the job's own params -- the core stamps it
   *  in when the job starts, so it survives renaming or deleting the persona
   *  and is still there when this history is re-read weeks later. */
  persona: PersonaMark | null;
};

const FINISHED: JobState[] = ["completed", "failed", "cancelled"];

export const isFinished = (state: JobState): boolean => FINISHED.includes(state);

/** Every job type a chat can hold -- "colibri" answers come from another
 *  runtime than "chat", and `/image` · `/video` put media in the thread. */
const CHAT_JOB_TYPES = ["chat", "colibri", "image", "video"];

const kindOf = (jobType: string): TurnKind =>
  jobType === "image" || jobType === "video" ? jobType : "text";

/** A job as a turn; `model` is only known up front for an explicit pick. */
export const turnFromJob = (job: Job, model: string | null = null): Turn => ({
  jobId: job.id,
  kind: kindOf(job.job_type),
  prompt: promptOf(job),
  answer: job.result ?? "",
  state: job.state,
  model,
  stats: null,
  error: job.error_text,
  persona: personaOf(job),
});

/** Whether a job is part of this session's conversation. */
function belongsTo(job: Job, sessionId: string | null): boolean {
  if (job.session_id !== sessionId) return false;
  // Drafting a prompt with the Prompt Assistant is a chat job too, but not
  // one the user had here.
  if (assistantKindOf(job)) return false;
  // "Unsorted" is one bucket shared by every view: an image without a session
  // may just as well come from the Image view. Only a real session proves it
  // was made in this chat.
  if (sessionId === null) return job.job_type === "chat" || job.job_type === "colibri";
  return CHAT_JOB_TYPES.includes(job.job_type);
}

/** A session's conversation, oldest first, rebuilt from the jobs table. */
export function historyOf(
  jobs: Job[],
  sessionId: string | null,
  modelNames: Map<string, string>,
): Turn[] {
  return jobs
    .filter((job) => belongsTo(job, sessionId))
    .sort((a, b) => a.created_at.localeCompare(b.created_at))
    .map((job) =>
      turnFromJob(job, job.model_id ? (modelNames.get(job.model_id) ?? job.model_id) : null),
    );
}

function matchEvent(events: JobEvent[], prefix: string, pattern: RegExp) {
  return events.find((e) => e.message.startsWith(prefix))?.message.match(pattern) ?? null;
}

/** A turn brought up to date with what its job says now. What the job does
 *  not say (yet) stays as it was. */
export function updateTurn(
  turn: Turn,
  job: Job,
  events: JobEvent[],
  modelNames: Map<string, string>,
): Turn {
  const autoPicked = matchEvent(events, "auto-selected model", /model\s+["“](.+)["”]/);
  const stats = matchEvent(events, "answered", /(\d+)\s+tokens,\s+([\d.]+)\s+tok\/s/);
  return {
    ...turn,
    answer: job.result ?? turn.answer,
    state: job.state,
    model:
      autoPicked?.[1] ?? (job.model_id ? modelNames.get(job.model_id) : undefined) ?? turn.model,
    stats: stats ? `${stats[1]} tokens · ${stats[2]} tok/s` : turn.stats,
    error: job.error_text,
    persona: personaOf(job) ?? turn.persona,
  };
}
