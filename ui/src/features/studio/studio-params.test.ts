import { expect, test } from "vitest";
import type { Job } from "../../lib/ipc";
import { appendPhrase, paramsOf, parseSeed, promptOf, snapTo, upscaleSummary } from "./studio-params";

const job = (params: unknown) => ({ params }) as Job;

test("a blank seed means random; a typed one is kept whole", () => {
  expect(parseSeed("  ")).toBeUndefined();
  expect(parseSeed("0")).toBe(0);
  expect(parseSeed("42")).toBe(42);
  expect(parseSeed("-1")).toBeUndefined();
});

test("sizes snap to the step and stay inside the limits", () => {
  expect(snapTo(1000, 64, 512, 2048)).toBe(1024);
  expect(snapTo(10, 64, 512, 2048)).toBe(512);
  expect(snapTo(9999, 64, 512, 2048)).toBe(2048);
});

test("a phrase joins a prompt with a comma, or starts an empty one", () => {
  expect(appendPhrase("a fox ", "snow")).toBe("a fox, snow");
  expect(appendPhrase(" ", "snow")).toBe("snow");
});

test("params that are missing or malformed read as empty", () => {
  expect(paramsOf(job(null))).toEqual({});
  expect(promptOf(job("nonsense"))).toBe("");
  expect(promptOf(job({ prompt: 3 }))).toBe("");
});

test("an upscale is described by its target size, or its factor", () => {
  expect(upscaleSummary({})).toBe("2.00× · ULTRA quality");
  expect(upscaleSummary({ resize_mode: "dimensions", width: 800, height: 600, quality: "HIGH" })).toBe(
    "800×600 · HIGH quality",
  );
});
