import { useEffect, useId, useRef, useState } from "react";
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
import { appendPhrase, clampCfg, NO_SOURCE, parseSeed, snapTo, sourceRef, type SourceImage } from "../studio/studio-params";
import { AskChip, StudioPanel } from "../studio/panels";
import type { Studio } from "../studio/use-studio";
import { HiresFixField } from "./HiresFixField";
import { DEFAULT_HIRES, toHiresParams, type HiresFixSettings } from "./hires-fix";
import { carryOver, defaultsFor, isKrea2, isSd15, STANDARD_DEFAULTS } from "./image-defaults";

const MIN_DIM = 512;
const MAX_DIM = 2048;
const DIM_STEP = 64;
const MAX_STEPS = 60;

const PRESETS = [
  { label: "Square", w: 1024, h: 1024 },
  { label: "Portrait", w: 832, h: 1216 },
  { label: "Landscape", w: 1216, h: 832 },
];

/** The middle-ground strength `LoraPicker` also starts a LoRA at. */
const DEFAULT_LORA_STRENGTH = 0.8;

const SMARTPHONE_LOOK =
  "natural window light, soft shadows, candid framing, shot on iphone, high detail skin";

const clampSteps = (n: number) => snapTo(n, 1, 1, MAX_STEPS);
const clampDim = (n: number) => snapTo(n, DIM_STEP, MIN_DIM, MAX_DIM);

/** A hand-over from another view: a LoRA to stack and a prompt to start from.
 *  Today Training's "Test now" is the only source. */
export type ImagePrefill = {
  loraModelId: string;
  prompt: string;
};

type Props = {
  studio: Studio;
  source: SourceImage;
  onSourceChange: (source: SourceImage) => void;
  seed: string;
  onSeedChange: (seed: string) => void;
  /** Applied once, then handed back via `onPrefillConsumed`. */
  prefill: ImagePrefill | null;
  onPrefillConsumed?: () => void;
};

/** The Image studio's prompt bar and the drawers behind it: text to image, or
 *  -- with a source image -- an edit instruction for it. */
export function ImageForm({
  studio,
  source,
  onSourceChange,
  seed,
  onSeedChange,
  prefill,
  onPrefillConsumed,
}: Props) {
  const { models, isComfyReady, isRendering } = studio;
  const checkpoints = models.filter((m) => m.roles.includes("base_diffusion"));

  const promptRef = useRef<HTMLTextAreaElement>(null);
  const [prompt, setPrompt] = useState("");
  const [negative, setNegative] = useState("");
  const [width, setWidth] = useState(STANDARD_DEFAULTS.width);
  const [height, setHeight] = useState(STANDARD_DEFAULTS.height);
  const [steps, setSteps] = useState(STANDARD_DEFAULTS.steps);
  const [cfg, setCfg] = useState(STANDARD_DEFAULTS.cfg);
  const [modelId, setModelId] = useState("auto");
  const [loras, setLoras] = useState<LoraParam[]>([]);
  const [hires, setHires] = useState<HiresFixSettings>(DEFAULT_HIRES);
  const ids = useId();
  const negativeId = `${ids}-negative`;
  const presetId = `${ids}-preset`;

  const checkpoint = checkpoints.find((m) => m.id === modelId);
  useCardPreview(checkpoint);
  const isFlux = checkpoint?.family === "flux";
  const isFlux2 = checkpoint?.family === "flux2";
  const sourceImage = sourceRef(source);
  const maxCfg = isFlux || isFlux2 ? 10 : 15;
  const isEditing = sourceImage !== "";

  /** Pick a checkpoint. Where its family's defaults differ from the current
   *  one's, every field still at the old default moves to the new one; a
   *  value the user changed stays. */
  const pickModel = (id: string) => {
    const from = defaultsFor(checkpoint ?? null);
    const to = defaultsFor(checkpoints.find((m) => m.id === id) ?? null);
    setModelId(id);
    if (from === to) return;
    setWidth((v) => carryOver(v, from.width, to.width));
    setHeight((v) => carryOver(v, from.height, to.height));
    setSteps((v) => carryOver(v, from.steps, to.steps));
    setCfg((v) => carryOver(v, from.cfg, to.cfg));
  };

  /** One-click recipe for the realistic phone-photo look: FLUX.2 [klein] 9B,
   *  its detail LoRA, low CFG, and a lighting phrase. */
  const applySmartphonePreset = () => {
    const isFlux2With = (role: Model["roles"][number]) => (m: Model) =>
      m.roles.includes(role) && m.family === "flux2";
    const base = models.find(isFlux2With("base_diffusion"));
    if (!base) {
      studio.setError("Import the FLUX.2 [klein] 9B stack first — Models tab → Discover.");
      return;
    }
    const lora = models.find(isFlux2With("lora"));
    pickModel(base.id);
    setCfg(1.5);
    setSteps(8);
    setLoras(lora ? [{ model_id: lora.id, strength: DEFAULT_LORA_STRENGTH }] : []);
    setPrompt((p) => appendPhrase(p.trim() ? p : "a candid photo", SMARTPHONE_LOOK));
  };

  // The hand-over is cleared at once, so coming back here later does not
  // overwrite a new draft.
  useEffect(() => {
    if (!prefill) return;
    setLoras((current) =>
      current.some((l) => l.model_id === prefill.loraModelId)
        ? current
        : [...current, { model_id: prefill.loraModelId, strength: DEFAULT_LORA_STRENGTH }],
    );
    setPrompt(prefill.prompt);
    onPrefillConsumed?.();
  }, [prefill, onPrefillConsumed]);

  const appendPrompt = (text: string) => setPrompt((p) => appendPhrase(p, text));
  const appendNegative = (text: string) => setNegative((n) => appendPhrase(n, text));

  const canGenerate = prompt.trim() !== "" && !isRendering && isComfyReady;

  const generate = () => {
    if (!canGenerate) return;
    // An edit keeps the source image's own size, so it takes no size, no
    // negative prompt and no hi-res pass.
    const task = isEditing
      ? { source_image: sourceImage }
      : {
          negative: negative.trim(),
          width: clampDim(width),
          height: clampDim(height),
          ...(hires.enabled && { hires: toHiresParams(hires) }),
        };
    void studio.generate({
      modelId: modelId === "auto" ? undefined : modelId,
      params: {
        prompt: prompt.trim(),
        ...task,
        steps: clampSteps(steps),
        cfg: clampCfg(cfg, maxCfg),
        seed: parseSeed(seed),
        ...(loras.length > 0 && { loras }),
      },
    });
  };

  return (
    <>
      <StudioPanel id="source" title="Edit a picture">
        <SourceImageField
          legend="Edit an existing image (optional)"
          noneLabel="None — generate from a prompt"
          placeholder="E:\\photos\\me.jpg"
          thumbnailAlt="The source this prompt will edit"
          value={source}
          onChange={onSourceChange}
          images={studio.finishedImages}
          port={studio.port}
          hint={(id) => <HelpHint area="image" setting="edit-source" describes={id} />}
        />
      </StudioPanel>

      <StudioPanel id="assistant" title="Prompt assistant">
        <PromptAssistant
          kind={isEditing ? "edit" : "image"}
          sessionId={studio.sessionId}
          onApplyPrompt={appendPrompt}
          onApplyNegative={isEditing ? undefined : appendNegative}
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
          {isEditing ? (
            <p className="muted">The edited image keeps the source image's own size.</p>
          ) : (
            <>
              <div className="field">
                <span>
                  <label htmlFor={negativeId}>Negative prompt</label>
                  <HelpHint area="image" setting="negative-prompt" describes={negativeId} />
                </span>
                <textarea
                  id={negativeId}
                  value={negative}
                  onChange={(e) => setNegative(e.target.value)}
                  rows={2}
                  spellCheck
                  placeholder="blurry, low quality, watermark"
                />
              </div>
              <PromptPresetPicker kind="negative" onApply={appendNegative} />
              <div className="studio__grid">
                <NumField
                  label="Width"
                  value={width}
                  step={DIM_STEP}
                  min={MIN_DIM}
                  max={MAX_DIM}
                  onChange={setWidth}
                  hint={(id) => <HelpHint area="image" setting="size" describes={id} />}
                />
                <NumField
                  label="Height"
                  value={height}
                  step={DIM_STEP}
                  min={MIN_DIM}
                  max={MAX_DIM}
                  onChange={setHeight}
                />
              </div>
            </>
          )}
          <div className="studio__grid">
            <NumField
              label="Steps"
              value={steps}
              step={1}
              min={1}
              max={MAX_STEPS}
              onChange={setSteps}
              hint={(id) => <HelpHint area="image" setting="steps" describes={id} />}
            />
            <NumField
              label={isFlux ? "Guidance" : "CFG"}
              value={cfg}
              step={0.5}
              min={1}
              max={maxCfg}
              onChange={setCfg}
              hint={(id) => <HelpHint area="image" setting="cfg" describes={id} />}
            />
          </div>
          <FamilyNote checkpoint={checkpoint} />
          <SeedField
            value={seed}
            onChange={onSeedChange}
            hint={(id) => <HelpHint area="image" setting="seed" describes={id} />}
          />
          {!isEditing && (
            <HiresFixField
              value={hires}
              onChange={setHires}
              width={clampDim(width)}
              height={clampDim(height)}
              steps={steps}
            />
          )}
          <div className="studio__row">
            <button id={presetId} type="button" className="chip" onClick={applySmartphonePreset}>
              Smartphone photo preset
            </button>
            <HelpHint area="image" setting="smartphone-preset" describes={presetId} />
          </div>
          <LoraPicker
            models={models}
            family={checkpoint?.family}
            base={checkpoint}
            selected={loras}
            onChange={setLoras}
          />
          <VramEstimateHint vramEstimateMb={checkpoint?.vram_estimate_mb} gpu={studio.gpu} />
        </StudioPanel>

        <div className="studio__ask">
          <header className="studio__ask-head">
            <h2>{isEditing ? "Edit an image" : "Generate an image"}</h2>
            {!isComfyReady && (
              <p className="muted">ComfyUI is not set up yet — open Diagnostics to install it.</p>
            )}
            {isComfyReady && studio.areModelsLoaded && checkpoints.length === 0 && (
              <p className="muted">
                No image checkpoint yet — import an SDXL <code>.safetensors</code> on the Models
                tab.
              </p>
            )}
            {isEditing && (
              <AskChip
                panel="source"
                label="Source picture"
                removeLabel="Stop editing"
                onRemove={() => {
                  onSourceChange(NO_SOURCE);
                  promptRef.current?.focus();
                }}
              />
            )}
            {isEditing && !isFlux2 && (
              <p className="is-warning">
                Editing needs the FLUX.2 [klein] 9B stack — pick it as the model.
              </p>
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
            aria-label={isEditing ? "Edit instruction" : "Prompt"}
            ref={promptRef}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            rows={2}
            spellCheck
            placeholder={
              isEditing
                ? "remove the blisters, make the hair blonde, add me to a train platform…"
                : "a red fox in the snow, cinematic lighting, highly detailed"
            }
          />
          <div className="studio__ask-row">
            <ModelField
              value={modelId}
              onChange={pickModel}
              models={checkpoints}
              hint={(id) => <HelpHint area="image" setting="model" describes={id} />}
            />
            {!isEditing && (
              <SizePresets
                presets={PRESETS}
                width={width}
                height={height}
                onChange={(w, h) => {
                  setWidth(w);
                  setHeight(h);
                }}
              />
            )}
            <button type="submit" className="btn btn--primary studio__go" disabled={!canGenerate}>
              {isRendering ? "Generating…" : "Generate"}
            </button>
          </div>
        </div>
      </form>
    </>
  );
}

/** What steps and CFG mean for the picked model family. */
function FamilyNote({ checkpoint }: { checkpoint?: Model }) {
  if (!checkpoint) return null;
  if (checkpoint.family === "flux") {
    return (
      <p className="muted">Flux runs at CFG 1 — this sets FluxGuidance (≈ 3–4 is typical).</p>
    );
  }
  if (checkpoint.family === "flux2") {
    return (
      <p className="muted">
        FLUX.2 Klein is fast/distilled — low CFG (≈1.5–2) and few steps (≈8) is typical.
      </p>
    );
  }
  if (isKrea2(checkpoint)) {
    return (
      <p className="muted">
        Krea 2 Turbo runs at 8 steps and CFG 1 (the RAW model wants ≈50 steps); a negative prompt
        only counts above CFG 1.
      </p>
    );
  }
  if (isSd15(checkpoint)) {
    return (
      <p className="muted">
        SD 1.5 works best at 512 px — defaults are 512×512, 20 steps, CFG 8.{" "}
        <HelpHint area="image" setting="sd15-defaults" />
      </p>
    );
  }
  return null;
}
