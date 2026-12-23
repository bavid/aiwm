import { expect, test } from "vitest";
import type { Job, Model } from "../../lib/ipc";
import { requestFor, titleFrom } from "./chat-request";
import { historyOf, turnFromJob, updateTurn } from "./turns";

const job = (over: Partial<Job>): Job =>
  ({ id: "j", job_type: "chat", state: "completed", session_id: "s1", model_id: null,
     params: { prompt: "hi" }, result: "hello", error_text: null, created_at: "1", ...over }) as Job;

const CONTEXT = { turns: [], sessionId: "s1", model: null };

test("a plain message goes to the chat model, Auto unless one is picked", () => {
  expect(requestFor("hi", CONTEXT).submission).toMatchObject({ job_type: "chat", model_id: undefined });
  const colibri = { id: "c", format: "colibri" } as Model;
  expect(requestFor("hi", { ...CONTEXT, model: colibri }).submission).toMatchObject({
    job_type: "colibri",
    model_id: "c",
    runtime_id: "colibri",
  });
});

test("commands route to image and video, whatever their case", () => {
  expect(requestFor("/image a bay", CONTEXT)).toMatchObject({
    prompt: "a bay",
    submission: { job_type: "image", params: { prompt: "a bay", width: 1024 } },
  });
  expect(requestFor("/VIDEO rain", CONTEXT).submission).toMatchObject({ job_type: "video" });
});

test("/edit takes the newest image, and says so when there is none", () => {
  const image = (id: string) => turnFromJob(job({ id, job_type: "image" }));
  const turns = [image("a"), image("b"), turnFromJob(job({}))];
  expect(requestFor("/edit bluer", { ...CONTEXT, turns }).submission).toMatchObject({
    job_type: "image",
    params: { source_image: "b" },
  });
  expect(() => requestFor("/edit bluer", CONTEXT)).toThrow("No image in this chat yet");
});

test("history is this session's own jobs, oldest first", () => {
  const jobs = [
    job({ id: "late", created_at: "3" }),
    job({ id: "early", created_at: "2", job_type: "image" }),
    job({ id: "other", session_id: "s2" }),
  ];
  expect(historyOf(jobs, "s1", new Map()).map((t) => t.jobId)).toEqual(["early", "late"]);
});

test("unsorted history leaves out media made in other views", () => {
  const jobs = [job({ id: "chat", session_id: null }), job({ id: "img", session_id: null, job_type: "image" })];
  expect(historyOf(jobs, null, new Map()).map((t) => t.jobId)).toEqual(["chat"]);
});

test("an update takes model and speed from the log and keeps what is not known yet", () => {
  const turn = turnFromJob(job({ state: "queued", result: null }), "Picked");
  expect(updateTurn(turn, job({ state: "running", result: null }), [], new Map()).model).toBe("Picked");
  const events = [
    { message: "auto-selected model “Qwen”" },
    { message: "answered: 12 tokens, 34.5 tok/s" },
  ] as Parameters<typeof updateTurn>[2];
  expect(updateTurn(turn, job({}), events, new Map())).toMatchObject({
    answer: "hello",
    model: "Qwen",
    stats: "12 tokens · 34.5 tok/s",
  });
});

test("a chat is named after its first three words", () => {
  expect(titleFrom("how do  bees fly")).toBe("how do bees");
});
