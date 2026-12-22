import type { Model, submitJob } from "../../lib/ipc";
import type { Turn } from "./turns";

type Submission = Parameters<typeof submitJob>[0];

/** `/image <prompt>`, `/video <prompt>` or `/edit <instruction>` at the start
 *  of a message goes to that capability instead of the chat model -- explicit,
 *  rather than guessing intent from natural language. */
const MEDIA_COMMAND = /^\/(image|video|edit)\s+(.+)$/is;

/** The studios' own starting values: a command skips their form. */
const IMAGE_DEFAULTS = { negative: "", width: 1024, height: 1024, steps: 25, cfg: 7 };
const VIDEO_DEFAULTS = { negative: "", width: 832, height: 480, length: 81, fps: 24, steps: 30, cfg: 5 };
const EDIT_DEFAULTS = { steps: 8, cfg: 1.5 };

const TITLE_WORDS = 3;

export type ChatRequest = {
  submission: Submission;
  /** The message without its command: names a new chat. */
  prompt: string;
};

/** Turns a message into the job it asks for. `/edit` works on the newest
 *  image of the conversation and throws when there is none. */
export function requestFor(
  text: string,
  { turns, sessionId, model }: { turns: Turn[]; sessionId: string | null; model: Model | null },
): ChatRequest {
  const session_id = sessionId ?? undefined;
  const command = text.match(MEDIA_COMMAND);

  if (!command) {
    // "Auto" always resolves onto llama.cpp; an explicit pick goes to the
    // runtime that serves its format.
    const runtime = model?.format === "colibri" ? "colibri" : "llamacpp";
    return {
      prompt: text,
      submission: {
        job_type: runtime === "colibri" ? "colibri" : "chat",
        model_id: model?.id,
        runtime_id: model ? runtime : undefined,
        params: { prompt: text },
        session_id,
      },
    };
  }

  const prompt = command[2].trim();
  switch (command[1].toLowerCase()) {
    case "video":
      return {
        prompt,
        submission: { job_type: "video", params: { prompt, ...VIDEO_DEFAULTS }, session_id },
      };
    case "edit": {
      const source = turns.findLast((t) => t.kind === "image");
      if (!source) {
        throw new Error(
          "No image in this chat yet to edit — generate one with /image first, or edit on the Image tab.",
        );
      }
      const params = { prompt, source_image: source.jobId, ...EDIT_DEFAULTS };
      return { prompt, submission: { job_type: "image", params, session_id } };
    }
    default:
      return {
        prompt,
        submission: { job_type: "image", params: { prompt, ...IMAGE_DEFAULTS }, session_id },
      };
  }
}

/** A new chat is named after the first words of its first message. */
export const titleFrom = (prompt: string): string =>
  prompt.split(/\s+/).slice(0, TITLE_WORDS).join(" ");
