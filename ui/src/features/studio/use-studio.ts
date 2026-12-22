import { useEffect, useMemo, useState } from "react";
import { humanize } from "../../lib/errors";
import {
  useAbout,
  useJobProgress,
  useJobs,
  useModels,
  useRuntimes,
  useSessions,
  useTelemetry,
} from "../../lib/hooks";
import {
  deleteJob,
  jobDetail,
  submitJob,
  type Job,
  type JobDetail,
  type UpscaleParams,
} from "../../lib/ipc";
import { isFinished } from "./studio-params";

type Capability = "image" | "video";

type Request = {
  params: Record<string, unknown>;
  modelId?: string;
};

/** Everything the Image and Video studios have in common: the session, the
 *  job being watched, the gallery, and the ways to start a job (generate,
 *  upscale, retry). A studio adds its own form on top. */
export function useStudio(capability: Capability, pollMs: number) {
  const port = useAbout()?.core_api_port ?? null;
  const { data: models } = useModels();
  const { data: runtimes } = useRuntimes();
  const { data: jobs } = useJobs();
  const { telemetry } = useTelemetry();
  const { data: sessions, refetch: refetchSessions } = useSessions(capability);
  const modelNames = useMemo(() => new Map((models ?? []).map((m) => [m.id, m.name])), [models]);
  const comfy = (runtimes ?? []).find((r) => r.id === "comfyui");

  const [sessionId, setSessionId] = useState<string | null>(null);
  const [pendingId, setPendingId] = useState<string | null>(null);
  const [detail, setDetail] = useState<JobDetail | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Real per-step progress straight from ComfyUI's own `/ws`, on top of the
  // poll below, which still carries state, output and events.
  const progress = useJobProgress(port, pendingId);

  useEffect(() => {
    if (!pendingId) return;
    let alive = true;
    const tick = async () => {
      const next = await jobDetail(pendingId).catch(() => null);
      if (!alive || !next) return;
      setDetail(next);
      if (isFinished(next.job)) setPendingId(null);
    };
    void tick();
    const id = setInterval(tick, pollMs);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [pendingId, pollMs]);

  const select = (id: string | null) => {
    setSelectedId(id);
    setDetail(null);
  };

  /** Submits a job and turns the Result panel over to it. */
  const start = async (job: Parameters<typeof submitJob>[0]) => {
    setError(null);
    try {
      const started = await submitJob(job);
      setPendingId(started.id);
      setSelectedId(started.id);
      setDetail({ job: started, events: [] });
    } catch (e) {
      setError(humanize(e));
    }
  };

  const remove = async (id: string) => {
    try {
      await deleteJob(id);
      if (selectedId === id) select(null);
    } catch (e) {
      setError(humanize(e));
    }
  };

  // A `blocked` job isn't running -- it waits for VRAM and may wait forever.
  // It must not lock the form: a smaller request can still go ahead.
  const isRendering = pendingId !== null && detail?.job.state !== "blocked";
  const completed = (jobs ?? []).filter((j) => j.state === "completed" && j.output_path);

  return {
    port,
    models: models ?? [],
    areModelsLoaded: models !== null,
    modelNames,
    gpu: telemetry?.gpu,
    jobs: jobs ?? [],
    isComfyReady: !comfy || !(comfy.detail ?? "").includes("not installed"),
    sessions,
    refetchSessions,
    sessionId,
    setSessionId,
    progress,
    isRendering,
    error,
    setError,
    selectedId,
    select,
    remove,
    selected:
      (detail?.job.id === selectedId ? detail.job : null) ??
      (jobs ?? []).find((j) => j.id === selectedId) ??
      null,
    selectedEvents: detail?.job.id === selectedId ? detail.events : [],
    /** Finished images, whatever their session: sources for an edit or a clip. */
    finishedImages: completed.filter((j) => j.job_type === "image"),
    gallery: completed.filter((j) => j.job_type === capability && j.session_id === sessionId),
    generate: ({ params, modelId }: Request) =>
      start({
        job_type: capability,
        model_id: modelId,
        session_id: sessionId ?? undefined,
        params,
      }),
    /** The core defaults everything but the source (2×, ULTRA quality). */
    upscale: (id: string) => {
      const params: UpscaleParams = { source: id };
      return start({ job_type: "upscale", session_id: sessionId ?? undefined, params });
    },
    /** A failed job's own params as a new job; the failed one stays as it is. */
    retry: (job: Job) =>
      start({
        job_type: job.job_type,
        model_id: job.model_id ?? undefined,
        session_id: job.session_id ?? sessionId ?? undefined,
        params: job.params,
      }),
  };
}

export type Studio = ReturnType<typeof useStudio>;
