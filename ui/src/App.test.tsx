import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import App from "./App";
import { installDevMock } from "./lib/dev-mock";

/** Every view, by its label in the top bar, with something only it shows. */
const VIEWS: [label: string, marker: RegExp][] = [
  ["AIWM, Home", /resident right now/i],
  ["Chat", /ask anything/i],
  ["Image", /generate an image/i],
  ["Video", /generate a video/i],
  ["Voice", /voice/i],
  ["Stories", /story/i],
  ["Dataset", /dataset/i],
  ["Training", /your loras/i],
  ["Jobs", /jobs/i],
  ["Agents", /agents/i],
  ["Models", /model library/i],
  ["Benchmark", /benchmark/i],
  ["Diagnostics", /diagnostics|log/i],
  ["Settings", /appearance/i],
  ["Help", /help/i],
];

/** Views that share a workspace appear in the bar once it is open. */
const WORKSPACE_OF: Record<string, string> = {
  Dataset: "Train",
  Training: "Train",
  Benchmark: "Train",
  Diagnostics: "Settings",
};

const nav = () => within(screen.getByRole("navigation", { name: "Views" }));

async function open(label: string) {
  if (label in WORKSPACE_OF) {
    await userEvent.click(nav().getByRole("button", { name: WORKSPACE_OF[label] }));
  }
  await userEvent.click(nav().getAllByRole("button", { name: label })[0]);
}

const activePanel = () => {
  const panel = document.querySelector<HTMLElement>(".main > div:not([hidden])");
  if (!panel) throw new Error("no visible view");
  return panel;
};

describe("App", () => {
  beforeAll(() => installDevMock());
  beforeEach(() => window.localStorage.clear());

  test.each(VIEWS)("shows the %s view without errors", async (label, marker) => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    render(<App />);
    await open(label);

    expect((await within(activePanel()).findAllByText(marker)).length).toBeGreaterThan(0);
    // Let the first round of requests land before looking for errors.
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(errors.mock.calls).toEqual([]);
  });

  test("keeps a typed prompt when switching to another view and back", async () => {
    render(<App />);
    await open("Image");
    await userEvent.type(within(activePanel()).getByLabelText("Prompt"), "a red fox");
    await open("Jobs");
    await open("Image");

    expect(within(activePanel()).getByLabelText("Prompt")).toHaveValue("a red fox");
  });
});
