import { expect, test } from "vitest";
import { clipEstimate, clipParams } from "./clip";

const FORM = { width: 832, height: 480, frames: 81, fps: 24, steps: 30 };

test("frames snap to 4k + 1 inside the limits", () => {
  const length = (frames: number) => clipParams({ ...FORM, frames }).length;
  expect([1, 80, 81, 84, 500].map(length)).toEqual([5, 81, 81, 85, 121]);
});

test("size, fps and steps are clamped to what the engine accepts", () => {
  expect(clipParams({ width: 5000, height: 1, frames: 81, fps: 99, steps: 0 })).toEqual({
    width: 1280,
    height: 128,
    length: 81,
    fps: 30,
    steps: 1,
  });
});

test("480p at 81 frames is the last comfortable clip", () => {
  expect(clipEstimate(clipParams(FORM))).toMatchObject({ isHeavy: false, minMinutes: 2, maxMinutes: 8 });
  expect(clipEstimate(clipParams({ ...FORM, frames: 85 })).isHeavy).toBe(true);
});
