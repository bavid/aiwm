import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, test, vi } from "vitest";
import { ConfirmProvider } from "../../components/ConfirmProvider";
import { installDevMock } from "../../lib/dev-mock";
import * as ipc from "../../lib/ipc";
import type { Job } from "../../lib/ipc";
import { ImageStudio } from "../image/Image";

const job = (over: Partial<Job>): Job =>
  ({
    id: "job-1",
    job_type: "image",
    state: "queued",
    model_id: null,
    session_id: null,
    params: { prompt: "a fox", seed: 7 },
    output_path: null,
    error_text: null,
    created_at: "2026-01-01T00:00:00Z",
    ...over,
  }) as Job;

let submit: ReturnType<typeof vi.spyOn>;

function setup(state: Partial<Job>, jobs: Job[] = []) {
  vi.spyOn(ipc, "listJobs").mockResolvedValue(jobs);
  vi.spyOn(ipc, "listModels").mockResolvedValue([]);
  vi.spyOn(ipc, "jobDetail").mockResolvedValue({ job: job(state), events: [] });
  render(
    <ConfirmProvider>
      <ImageStudio />
    </ConfirmProvider>,
  );
}

const promptBox = () => screen.getByRole("textbox", { name: "Prompt" });
const card = (name: string) =>
  within(screen.getByRole("heading", { name }).closest("section") as HTMLElement);

beforeEach(() => {
  vi.restoreAllMocks();
  installDevMock();
  submit = vi.spyOn(ipc, "submitJob").mockResolvedValue(job({}));
});

test("a running render locks the form and can be stopped", async () => {
  const cancel = vi.spyOn(ipc, "cancelJob").mockResolvedValue(undefined as never);
  setup({ state: "running" });
  await userEvent.type(promptBox(), "a fox");
  await userEvent.click(screen.getByRole("button", { name: "Generate" }));

  expect(await screen.findByRole("button", { name: "Generating…" })).toBeDisabled();
  expect(submit).toHaveBeenCalledWith(
    expect.objectContaining({
      job_type: "image",
      params: expect.objectContaining({ prompt: "a fox", width: 1024, height: 1024 }),
    }),
  );
  await userEvent.click(card("Result").getByRole("button", { name: "Stop" }));
  expect(cancel).toHaveBeenCalledWith("job-1");
});

test("a render waiting for VRAM leaves the form usable", async () => {
  setup({ state: "blocked", error_text: "needs 12 GB" });
  await userEvent.type(promptBox(), "a fox");
  await userEvent.click(screen.getByRole("button", { name: "Generate" }));

  expect(await screen.findByText("needs 12 GB")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Generate" })).toBeEnabled();
});

test("a failed render can be tried again with the same settings", async () => {
  setup({ state: "failed", error_text: "out of memory" });
  await userEvent.type(promptBox(), "a fox");
  await userEvent.click(screen.getByRole("button", { name: "Generate" }));
  await userEvent.click(await screen.findByRole("button", { name: "Try again" }));

  expect(submit).toHaveBeenCalledTimes(2);
  expect(submit).toHaveBeenLastCalledWith(
    expect.objectContaining({ params: { prompt: "a fox", seed: 7 } }),
  );
});

test("a rejected request says why", async () => {
  submit.mockRejectedValue("configuration error: no checkpoint");
  setup({});
  await userEvent.type(promptBox(), "a fox");
  await userEvent.click(screen.getByRole("button", { name: "Generate" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("no checkpoint");
});

test("a finished image lends its seed, and becomes the next source", async () => {
  const done = job({ state: "completed", output_path: "x.png" });
  setup(done, [done]);
  await userEvent.click(await card("Gallery").findByRole("button", { name: "a fox" }));
  await userEvent.click(await screen.findByRole("button", { name: "reuse" }));
  expect(screen.getByRole("textbox", { name: "Seed" })).toHaveValue("7");

  await userEvent.click(screen.getByRole("button", { name: "Use as base" }));
  await waitFor(() =>
    expect(screen.getByRole("heading", { name: "Edit an image" })).toBeInTheDocument(),
  );
  expect(screen.getByRole("combobox", { name: "A finished image" })).toHaveValue("job-1");
});
