import { useEffect, useRef, useState } from "react";
import { humanize } from "../../lib/errors";
import { useJobs } from "../../lib/hooks";
import { deleteJob, jobDetail, renameSession, submitJob, type Model } from "../../lib/ipc";
import { requestFor, titleFrom } from "./chat-request";
import { historyOf, isFinished, turnFromJob, updateTurn, type Turn } from "./turns";

const POLL_MS = 350;

/** One session's conversation: its history, the answer being written, and
 *  sending the next message. */
export function useConversation(sessionId: string | null, modelNames: Map<string, string>) {
  const { data: jobs } = useJobs();
  const [turns, setTurns] = useState<Turn[]>([]);
  const [pendingId, setPendingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Which session `turns` shows; `undefined` = nothing loaded yet. History is
  // read once per session: afterwards `turns` is ahead of the slower jobs
  // poll, which would otherwise undo a message just sent.
  const loadedFor = useRef<string | null | undefined>(undefined);

  useEffect(() => {
    if (!jobs || loadedFor.current === sessionId) return;
    loadedFor.current = sessionId;
    setTurns(historyOf(jobs, sessionId, modelNames));
  }, [jobs, modelNames, sessionId]);

  useEffect(() => {
    if (!pendingId) return;
    let alive = true;
    const tick = async () => {
      const detail = await jobDetail(pendingId).catch(() => null);
      if (!alive || !detail) return;
      const { job, events } = detail;
      setTurns((all) =>
        all.map((t) => (t.jobId === job.id ? updateTurn(t, job, events, modelNames) : t)),
      );
      if (isFinished(job.state)) setPendingId(null);
    };
    void tick();
    const id = setInterval(tick, POLL_MS);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [pendingId, modelNames]);

  // A `blocked` job waits for VRAM and may wait forever, so it does not count
  // as answering: the user can send something else.
  const isAnswering =
    pendingId !== null && turns.find((t) => t.jobId === pendingId)?.state !== "blocked";

  /** Resolves to whether the message went out (and can leave the composer). */
  const send = async (text: string, model: Model | null): Promise<boolean> => {
    setError(null);
    try {
      const { submission, prompt } = requestFor(text, { turns, sessionId, model });
      const job = await submitJob(submission);
      setTurns((all) => [...all, { ...turnFromJob(job, model?.name ?? null), prompt }]);
      setPendingId(job.id);
      if (turns.length === 0 && sessionId) {
        // Only a nicer name -- the chat works without it.
        renameSession(sessionId, titleFrom(prompt)).catch(() => {});
      }
      return true;
    } catch (e) {
      setError(humanize(e));
      return false;
    }
  };

  const remove = async (jobId: string) => {
    try {
      await deleteJob(jobId);
      setTurns((all) => all.filter((t) => t.jobId !== jobId));
    } catch (e) {
      setError(humanize(e));
    }
  };

  return { turns, isAnswering, error, send, remove };
}
