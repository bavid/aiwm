import { expect, test } from "vitest";
import type { Model } from "../../lib/ipc";
import { groupModels, matchesSearch, modelFacts } from "./library-groups";

const model = (over: Partial<Model>): Model =>
  ({ id: "m", name: "Model", family: null, arch: null, quant: null, roles: [], runtimes: [],
     param_count: null, ctx_max: null, ...over }) as Model;

test("models are grouped by purpose, pinned first, without empty groups", () => {
  const groups = groupModels(
    [
      model({ id: "vae", roles: ["vae"] }),
      model({ id: "chat-a", roles: ["chat"] }),
      model({ id: "chat-b", roles: ["coding"] }),
    ],
    (id) => id === "chat-b",
  );
  expect(groups.map((g) => [g.label, g.models.map((m) => m.id)])).toEqual([
    ["Language", ["chat-b", "chat-a"]],
    ["Supporting files", ["vae"]],
  ]);
});

test("every word of a search has to match somewhere", () => {
  const qwen = model({ name: "Qwen2.5 Coder", family: "qwen2", roles: ["coding"] });
  expect(matchesSearch(qwen, ["daily"], "qwen DAILY")).toBe(true);
  expect(matchesSearch(qwen, [], "qwen daily")).toBe(false);
  expect(matchesSearch(qwen, [], "")).toBe(true);
});

test("facts leave out what is unknown", () => {
  expect(modelFacts(model({ family: "wan", runtimes: ["comfyui"] }))).toBe("wan · comfyui");
  expect(
    modelFacts(model({ arch: "llama", quant: "Q4_K_M", param_count: 7.6e9, ctx_max: 32768 })),
  ).toBe("llama · Q4_K_M · 7.6 B params · 32K context");
});
