import { snapTo } from "../studio/studio-params";

export const MIN_DIM = 128;
export const MAX_DIM = 1280;
export const DIM_STEP = 16;
export const MIN_FRAMES = 5;
export const MAX_FRAMES = 121;
export const MIN_FPS = 8;
export const MAX_FPS = 30;
export const MAX_STEPS = 60;

// Wan's comfort zone -- bigger or longer is much slower and near the 16 GB edge.
const EASY_PIXELS = 832 * 480;
export const EASY_FRAMES = 81;

export type ClipParams = {
  width: number;
  height: number;
  length: number;
  fps: number;
  steps: number;
};

/** Wan wants `(frames - 1) % 4 == 0`: snaps to the nearest `4k + 1`. */
const snapFrames = (n: number) => snapTo(n - 1, 4, MIN_FRAMES - 1, MAX_FRAMES - 1) + 1;

/** The numbers typed into the form as a job the engine accepts. */
export function clipParams(form: {
  width: number;
  height: number;
  frames: number;
  fps: number;
  steps: number;
}): ClipParams {
  return {
    width: snapTo(form.width, DIM_STEP, MIN_DIM, MAX_DIM),
    height: snapTo(form.height, DIM_STEP, MIN_DIM, MAX_DIM),
    length: snapFrames(form.frames),
    fps: snapTo(form.fps, 1, MIN_FPS, MAX_FPS),
    steps: snapTo(form.steps, 1, 1, MAX_STEPS),
  };
}

/** How long the clip runs and, very roughly, how long it takes to render. */
export function clipEstimate({ width, height, length, fps, steps }: ClipParams) {
  const pixels = width * height;
  const load = (length / EASY_FRAMES) * (steps / 25) * (pixels / EASY_PIXELS);
  const minMinutes = Math.max(1, Math.round(load * 2));
  return {
    seconds: length / fps,
    isHeavy: pixels > EASY_PIXELS || length > EASY_FRAMES,
    minMinutes,
    maxMinutes: Math.max(minMinutes + 1, Math.round(load * 7)),
  };
}
