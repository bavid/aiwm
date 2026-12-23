import { describe, expect, test } from "vitest";
import { cardMemory, fitOnCard, toneOf } from "./card-memory";
import type { Model, RuntimeStatus } from "./ipc";

const model = (id: string, roles: string[]) => ({ id, name: id.toUpperCase(), roles }) as Model;
const runtime = (over: Partial<RuntimeStatus>): RuntimeStatus => ({
  id: "llamacpp",
  kind: "llama_cpp",
  health: "healthy",
  vram_used_mb: 0,
  detail: null,
  loaded_models: [],
  ...over,
});
const gpu = { vram_total_mb: 16_000, vram_used_mb: 7_400 };

describe("cardMemory", () => {
  test("counts what no runtime holds as other programs", () => {
    const loaded = runtime({ vram_used_mb: 6_400, loaded_models: [{ model_id: "a", vram_mb: 6_400 }] });
    const memory = cardMemory(gpu, [loaded], [model("a", ["chat"])]);

    expect(memory.blocks).toEqual([{ id: "a", label: "A", mb: 6_400, tone: "chat" }]);
    expect(memory.othersMb).toBe(1_000);
    expect(memory.freeMb).toBe(8_600);
  });

  test("shows a runtime that holds memory without naming a model", () => {
    const memory = cardMemory(gpu, [runtime({ id: "comfyui", vram_used_mb: 2_000 })], []);
    expect(memory.blocks).toEqual([{ id: "comfyui", label: "ComfyUI", mb: 2_000, tone: "neutral" }]);
  });

  test("never goes below zero when an estimate is above the reading", () => {
    const loaded = runtime({ loaded_models: [{ model_id: "a", vram_mb: 17_000 }] });
    const memory = cardMemory(gpu, [loaded], []);
    expect(memory.othersMb).toBe(0);
    expect(memory.freeMb).toBe(0);
  });
});

describe("fitOnCard", () => {
  const memory = cardMemory({ vram_total_mb: 16_000, vram_used_mb: 1_000 }, [], []);

  test("says how much stays free", () => {
    expect(fitOnCard(memory, 9_000, 0)).toEqual({ fits: true, marginMb: 6_000, needsRoom: false });
  });

  test("says how much is missing", () => {
    expect(fitOnCard(memory, 20_000, 0)).toEqual({ fits: false, marginMb: 5_000, needsRoom: false });
  });

  test("respects the limit from Settings", () => {
    expect(fitOnCard(memory, 9_000, 8_000)).toEqual({ fits: false, marginMb: 1_000, needsRoom: false });
  });

  test("goes beside a loaded model where there is room, else in its place", () => {
    const loaded = runtime({ loaded_models: [{ model_id: "a", vram_mb: 6_000 }] });
    const busy = cardMemory({ vram_total_mb: 16_000, vram_used_mb: 7_000 }, [loaded], []);
    expect(fitOnCard(busy, 4_000, 0)).toEqual({ fits: true, marginMb: 5_000, needsRoom: false });
    expect(fitOnCard(busy, 12_000, 0)).toEqual({ fits: true, marginMb: 3_000, needsRoom: true });
  });
});

test("toneOf goes by what the model is for", () => {
  expect(toneOf(model("a", ["base_diffusion"]))).toBe("image");
  expect(toneOf(model("a", ["base_video"]))).toBe("video");
  expect(toneOf(model("a", ["vae"]))).toBe("neutral");
  expect(toneOf(undefined)).toBe("neutral");
});
