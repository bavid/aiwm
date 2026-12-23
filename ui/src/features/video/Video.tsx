import { useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import type { SessionSidebarLabels } from "../../components/SessionSidebar";
import type { Job, JobEvent, VideoParams } from "../../lib/ipc";
import { Detail, JobResult, SeedDetail } from "../studio/JobResult";
import { EmptyStage } from "../studio/EmptyStage";
import type { PanelId } from "../studio/panel-context";
import { StudioPage } from "../studio/StudioPage";
import { paramsOf } from "../studio/studio-params";
import { useStudio } from "../studio/use-studio";
import { VideoForm } from "./VideoForm";
import "./video.css";

const POLL_MS = 900;

const SESSION_LABELS: SessionSidebarLabels = {
  create: "+ New session",
  createdName: "New session",
  empty: "No sessions yet.",
  deleteNote: "Its clips stay in your history, just ungrouped.",
  unsorted: "Ungrouped clips",
};

export function VideoStudio() {
  const studio = useStudio("video", POLL_MS);
  // Shared by both halves: a result can lend the form its seed.
  const [seed, setSeed] = useState("");
  const [openPanel, setOpenPanel] = useState<PanelId | null>(null);

  return (
    <StudioPage
      studio={studio}
      kind="video"
      labels={SESSION_LABELS}
      sessionsHint={(id) => <HelpHint area="video" setting="sessions" describes={id} />}
      sourceLabel="Start frame"
      openPanel={openPanel}
      onOpenPanel={setOpenPanel}
      form={
        <VideoForm
          studio={studio}
          seed={seed}
          onSeedChange={setSeed}
        />
      }
      result={
        <JobResult
          studio={studio}
          kind="video"
          empty={<EmptyStage kind="video" />}
          waitingText={latestProgress(studio.selectedEvents)}
          patience={
            studio.selected?.job_type === "upscale"
              ? "This can take a while for a longer clip."
              : "This can take several minutes."
          }
          details={(job) => (
            <VideoDetails job={job} modelNames={studio.modelNames} onReuseSeed={setSeed} />
          )}
        />
      }
    />
  );
}

/** The newest log line that says how the render is getting on. */
function latestProgress(events: JobEvent[]): string | null {
  const isProgress = ({ message }: JobEvent) =>
    message.startsWith("rendering ") ||
    message.startsWith("image→video") ||
    message.includes("takes several minutes");
  return events.findLast(isProgress)?.message ?? null;
}

function VideoDetails({
  job,
  modelNames,
  onReuseSeed,
}: {
  job: Job;
  modelNames: Map<string, string>;
  onReuseSeed: (seed: string) => void;
}) {
  const p = paramsOf<VideoParams>(job);
  return (
    <>
      <Detail label="Prompt">{p.prompt}</Detail>
      <Detail label="Negative">{p.negative}</Detail>
      <Detail label="Start frame" isNumeric>
        {p.init_image}
      </Detail>
      <Detail label="Model">
        {job.model_id ? (modelNames.get(job.model_id) ?? job.model_id) : "—"}
      </Detail>
      {p.width && p.height && (
        <Detail label="Clip" isNumeric>
          {p.width}×{p.height} · {p.length ?? "?"}f @ {p.fps ?? "?"}fps
          {p.length && p.fps && ` (~${(p.length / p.fps).toFixed(1)}s)`} · {p.steps ?? "?"} steps ·
          cfg {p.cfg ?? "?"}
        </Detail>
      )}
      <SeedDetail seed={p.seed} onReuse={onReuseSeed} />
    </>
  );
}
