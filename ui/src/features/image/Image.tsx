import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import type { SessionSidebarLabels } from "../../components/SessionSidebar";
import type { ImageParams, Job } from "../../lib/ipc";
import { Detail, JobResult, SeedDetail } from "../studio/JobResult";
import { EmptyStage } from "../studio/EmptyStage";
import type { PanelId } from "../studio/panel-context";
import { StudioPage } from "../studio/StudioPage";
import { NO_SOURCE, paramsOf, type SourceImage } from "../studio/studio-params";
import { useStudio } from "../studio/use-studio";
import { ImageForm, type ImagePrefill } from "./ImageForm";
import { hiresAutoSteps, hiresFinalDim } from "./hires-fix";
import { STANDARD_DEFAULTS } from "./image-defaults";

export type { ImagePrefill };

const POLL_MS = 700;

const SESSION_LABELS: SessionSidebarLabels = {
  create: "+ New session",
  createdName: "New session",
  empty: "No sessions yet.",
  deleteNote: "Its images stay in your history, just ungrouped.",
  unsorted: "Ungrouped images",
};

type Props = {
  prefill?: ImagePrefill | null;
  onPrefillConsumed?: () => void;
};

export function ImageStudio({ prefill = null, onPrefillConsumed }: Props) {
  const studio = useStudio("image", POLL_MS);
  // Shared by both halves: a result can become the next source, or lend its seed.
  const [source, setSource] = useState<SourceImage>(NO_SOURCE);
  const [seed, setSeed] = useState("");
  const [openPanel, setOpenPanel] = useState<PanelId | null>(null);
  const useAsBaseId = useId();

  return (
    <StudioPage
      studio={studio}
      kind="image"
      labels={SESSION_LABELS}
      sessionsHint={(id) => <HelpHint area="image" setting="sessions" describes={id} />}
      sourceLabel="Edit"
      openPanel={openPanel}
      onOpenPanel={setOpenPanel}
      form={
        <ImageForm
          studio={studio}
          source={source}
          onSourceChange={setSource}
          seed={seed}
          onSeedChange={setSeed}
          prefill={prefill}
          onPrefillConsumed={onPrefillConsumed}
        />
      }
      result={
        <JobResult
          studio={studio}
          kind="image"
          empty={<EmptyStage kind="image" />}
          details={(job) => (
            <ImageDetails job={job} modelNames={studio.modelNames} onReuseSeed={setSeed} />
          )}
          actions={(job) => (
            <>
              <button
                id={useAsBaseId}
                type="button"
                className="btn btn--sm"
                onClick={() => {
                  setSource({ jobId: job.id, path: "" });
                  setOpenPanel("source");
                }}
              >
                Use as base
              </button>
              <HelpHint area="image" setting="use-as-base" describes={useAsBaseId} />
            </>
          )}
        />
      }
    />
  );
}

function ImageDetails({
  job,
  modelNames,
  onReuseSeed,
}: {
  job: Job;
  modelNames: Map<string, string>;
  onReuseSeed: (seed: string) => void;
}) {
  const p = paramsOf<ImageParams>(job);
  // The engine writes the final size and the second pass's steps back only
  // once the job runs, so work them out the same way for one still waiting.
  const finalDim = (requested: number, output?: number | null) =>
    output ?? (p.hires ? hiresFinalDim(requested, p.hires.scale_by) : requested);
  const size =
    p.width && p.height
      ? {
          requested: `${p.width}×${p.height}`,
          final: `${finalDim(p.width, p.output_width)}×${finalDim(p.height, p.output_height)}`,
        }
      : null;

  return (
    <>
      <Detail label={p.source_image ? "Edit instruction" : "Prompt"}>{p.prompt}</Detail>
      <Detail label="Edited from" isNumeric>
        {p.source_image}
      </Detail>
      <Detail label="Negative">{p.negative}</Detail>
      <Detail label="Model">
        {job.model_id ? (modelNames.get(job.model_id) ?? job.model_id) : "—"}
      </Detail>
      {size && (
        <Detail label="Size" isNumeric>
          {size.final} · {p.steps ?? "?"} steps · cfg {p.cfg ?? "?"}
        </Detail>
      )}
      {size && p.hires && (
        <Detail label="Hi-res fix" isNumeric>
          {size.requested} → {size.final} · denoise {p.hires.denoise.toFixed(2)} ·{" "}
          {p.hires.steps ?? hiresAutoSteps(p.steps ?? STANDARD_DEFAULTS.steps)} steps ·{" "}
          {p.hires.upscale_method ?? "nearest-exact"}
        </Detail>
      )}
      <SeedDetail seed={p.seed} onReuse={onReuseSeed} />
    </>
  );
}
