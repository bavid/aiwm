import { useRef, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { LoraPicker } from "../../components/LoraPicker";
import { NumField } from "../../components/NumField";
import { PromptAssistant } from "../../components/PromptAssistant";
import { PromptPresetPicker } from "../../components/PromptPresetPicker";
import { VramEstimateHint } from "../../components/VramEstimateHint";
import type { LoraParam, Model } from "../../lib/ipc";
import { useCardPreview } from "../../shell/card-preview";
import {
  ModelField,
  SeedField,
  SizePresets,
  SourceImageField,
} from "../studio/fields";
import { appendPhrase, clampCfg, NO_SOURCE, parseSeed, sourceRef, type SourceImage } from "../studio/studio-params";
import { AskChip, StudioPanel } from "../studio/panels";
import type { Studio } from "../studio/use-studio";
import {
  clipEstimate,
  clipParams,
  DIM_STEP,
  EASY_FRAMES,
  MAX_DIM,
  MAX_FPS,
  MAX_FRAMES,
  MAX_STEPS,
  MIN_DIM,
  MIN_FPS,
  MIN_FRAMES,
} from "./clip";

const PRESETS = [
  { label: "Landscape", w: 832, h: 480 },
  { label: "Portrait", w: 480, h: 832 },
  { label: "Square", w: 512, h: 512 },
  { label: "HD 720p", w: 1280, h: 720 },
];

const MAX_CFG = 15;

type Props = {
  studio: Studio;
  seed: string;
  onSeedChange: (seed: string) => void;
};

/** The Video studio's prompt bar and drawers: text to video, or a clip that starts from an image. */
export function VideoForm({ studio, seed, onSeedChange }: Props) {
  const { models, isComfyReady, isRendering } = studio;
  const videoModels = models.filter((m) => m.roles.includes("base_video"));

  const promptRef = useRef<HTMLTextAreaElement>(null);
  const [prompt, setPrompt] = useState("");
  const [negative, setNegative] = useState("");
  const [width, setWidth] = useState(832);
  const [height, setHeight] = useState(480);
  const [frames, setFrames] = useState(EASY_FRAMES);
  const [fps, setFps] = useState(24);
  const [steps, setSteps] = useState(30);
  const [cfg, setCfg] = useState(5);
  const [modelId, setModelId] = useState("auto");
  const [loras, setLoras] = useState<LoraParam[]>([]);
  const [startFrame, setStartFrame] = useState<SourceImage>(NO_SOURCE);

  const model = videoModels.find((m) => m.id === modelId);
  useCardPreview(model);
  const clip = clipParams({ width, height, frames, fps, steps });
  const estimate = clipEstimate(clip);

  const appendPrompt = (text: string) => setPrompt((p) => appendPhrase(p, text));
  const appendNegative = (text: string) => setNegative((n) => appendPhrase(n, text));

  const canGenerate = prompt.trim() !== "" && !isRendering && isComfyReady;

  const generate = () => {
    if (!canGenerate) return;
    const startImage = sourceRef(startFrame);
    void studio.generate({
      modelId: modelId === "auto" ? undefined : modelId,
      params: {
        prompt: prompt.trim(),
        negative: negative.trim(),
        ...clip,
        cfg: clampCfg(cfg, MAX_CFG),
        seed: parseSeed(seed),
        ...(startImage && { init_image: startImage }),
        ...(loras.length > 0 && { loras }),
      },
    });
  };

  return (
    <>
      <StudioPanel id="source" title="Start from a picture">
        <SourceImageField
          legend="Start from an image (optional)"
          noneLabel="None — text to video"
          placeholder="E:\\shots\\frame_01.png"
          thumbnailAlt="start frame"
          value={startFrame}
          onChange={setStartFrame}
          images={studio.finishedImages}
          port={studio.port}
          hint={(id) => <HelpHint area="video" setting="start-frame" describes={id} />}
        />
      </StudioPanel>

      <StudioPanel id="assistant" title="Prompt assistant">
        <PromptAssistant
          kind="video"
          sessionId={studio.sessionId}
          onApplyPrompt={appendPrompt}
          onApplyNegative={appendNegative}
        />
      </StudioPanel>

      <form
        className="studio__form"
        // The limits are applied on submit. The browser cannot point at a field
        // in a closed drawer, and would refuse without a word.
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          generate();
        }}
      >
        <StudioPanel id="settings" title="Settings">
          <PromptPresetPicker kind="positive" onApply={appendPrompt} />
          <label className="field">
            <span>Negative prompt</span>
            <textarea
              value={negative}
              onChange={(e) => setNegative(e.target.value)}
              rows={2}
              spellCheck
              placeholder="blurry, jitter, warped faces, low quality"
            />
          </label>
          <PromptPresetPicker kind="negative" onApply={appendNegative} />
          <div className="studio__grid">
            <NumField
              label="Width"
              value={width}
              step={DIM_STEP}
              min={MIN_DIM}
              max={MAX_DIM}
              onChange={setWidth}
              hint={(id) => <HelpHint area="video" setting="size" describes={id} />}
            />
            <NumField
              label="Height"
              value={height}
              step={DIM_STEP}
              min={MIN_DIM}
              max={MAX_DIM}
              onChange={setHeight}
            />
            <NumField
              label="Frames"
              value={frames}
              step={4}
              min={MIN_FRAMES}
              max={MAX_FRAMES}
              onChange={setFrames}
              hint={(id) => <HelpHint area="video" setting="frames" describes={id} />}
            />
            <NumField
              label="FPS"
              value={fps}
              step={1}
              min={MIN_FPS}
              max={MAX_FPS}
              onChange={setFps}
              hint={(id) => <HelpHint area="video" setting="fps" describes={id} />}
            />
            <NumField
              label="Steps"
              value={steps}
              step={1}
              min={1}
              max={MAX_STEPS}
              onChange={setSteps}
              hint={(id) => <HelpHint area="video" setting="steps" describes={id} />}
            />
            <NumField
              label="CFG"
              value={cfg}
              step={0.5}
              min={1}
              max={MAX_CFG}
              onChange={setCfg}
              hint={(id) => <HelpHint area="video" setting="cfg" describes={id} />}
            />
            <SeedField
              value={seed}
              onChange={onSeedChange}
              hint={(id) => <HelpHint area="video" setting="seed" describes={id} />}
            />
          </div>
          <VramEstimateHint vramEstimateMb={model?.vram_estimate_mb} gpu={studio.gpu} />
          <LoraPicker
            models={models}
            family={model?.family}
            base={model}
            selected={loras}
            onChange={setLoras}
          />
          <p className={estimate.isHeavy ? "video__note video__note--warn" : "video__note"}>
            ~{estimate.seconds.toFixed(1)}s clip · very rough guess {estimate.minMinutes}–
            {estimate.maxMinutes} min on a 16 GB card (not yet calibrated). Video is slow — minutes,
            not seconds. The window stays usable while it renders.
            {estimate.isHeavy &&
              " Above 480p / 81 frames is much slower and can run out of VRAM."}{" "}
            <HelpHint area="video" setting="time-estimate" />
          </p>
        </StudioPanel>

        <div className="studio__ask">
          <header className="studio__ask-head">
            <h2>Generate a video</h2>
            <p className="muted numeric">
              ~{estimate.seconds.toFixed(1)}s clip, very roughly {estimate.minMinutes}–
              {estimate.maxMinutes} min
            </p>
            {isComfyReady ? (
              studio.areModelsLoaded && (
                <MissingModels models={models} hasModel={videoModels.length > 0} />
              )
            ) : (
              <p className="muted">ComfyUI is not set up yet — open Diagnostics to install it.</p>
            )}
            {estimate.isHeavy && (
              <p className="is-warning">Above 480p / 81 frames: slow, and can run out of VRAM</p>
            )}
            {sourceRef(startFrame) !== "" && (
              <AskChip
                panel="source"
                label="Start frame"
                removeLabel="Start without a picture"
                onRemove={() => {
                  setStartFrame(NO_SOURCE);
                  promptRef.current?.focus();
                }}
              />
            )}
            {loras.length > 0 && (
              <AskChip
                panel="settings"
                label={loras.length === 1 ? "1 LoRA" : `${loras.length} LoRAs`}
                removeLabel="Use no LoRA"
                onRemove={() => {
                  setLoras([]);
                  promptRef.current?.focus();
                }}
              />
            )}
          </header>
          <textarea
            aria-label="Prompt"
            ref={promptRef}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            rows={2}
            spellCheck
            placeholder="a paper boat drifting down a rain-soaked street, slow dolly shot"
          />
          <div className="studio__ask-row">
            <ModelField
              value={modelId}
              onChange={setModelId}
              models={videoModels}
              hint={(id) => <HelpHint area="video" setting="model" describes={id} />}
            />
            <SizePresets
              presets={PRESETS}
              width={width}
              height={height}
              onChange={(w, h) => {
                setWidth(w);
                setHeight(h);
              }}
            />
            <button type="submit" className="btn btn--primary studio__go" disabled={!canGenerate}>
              {isRendering ? "Rendering…" : "Generate"}
            </button>
          </div>
        </div>
      </form>
    </>
  );
}

/** Wan is three files. Says which of them are still missing. */
function MissingModels({ models, hasModel }: { models: Model[]; hasModel: boolean }) {
  if (!hasModel) {
    return (
      <p className="muted">
        No video model yet — import <strong>Wan 2.2 TI2V-5B</strong> as a “Video model” on the
        Models tab (it also needs the umt5 text encoder and the Wan VAE).
      </p>
    );
  }
  const has = (role: Model["roles"][number], name: RegExp) =>
    models.some((m) => m.roles.includes(role) && name.test(m.name + m.file_path));
  const needsEncoder = !has("text_encoder", /umt5/i);
  const needsVae = !has("vae", /wan/i);
  if (!needsEncoder && !needsVae) return null;
  return (
    <p className="muted">
      Wan also needs{" "}
      {needsEncoder && (
        <>
          the <code>umt5</code> text encoder
        </>
      )}
      {needsEncoder && needsVae && " and "}
      {needsVae && (
        <>
          its VAE (<code>wan2.2_vae</code>)
        </>
      )}{" "}
      — import {needsEncoder && needsVae ? "them" : "it"} on the Models tab.
    </p>
  );
}
