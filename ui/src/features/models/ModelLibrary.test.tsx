import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, test } from "vitest";
import { ConfirmProvider } from "../../components/ConfirmProvider";
import { installDevMock } from "../../lib/dev-mock";
import type { Model } from "../../lib/ipc";
import { ModelLibrary } from "./ModelLibrary";

const model = (over: Partial<Model>): Model =>
  ({
    format: "gguf",
    roles: ["chat"],
    runtimes: ["llamacpp"],
    size_bytes: 6_000_000_000,
    file_path: "x.gguf",
    vram_estimate_mb: 6_144,
    param_count: null,
    ctx_max: null,
    ...over,
  }) as Model;

const MODELS = [
  model({ id: "small", name: "Small" }),
  model({ id: "huge", name: "Huge", vram_estimate_mb: 40_000 }),
  model({ id: "unknown", name: "Unknown", vram_estimate_mb: null }),
];

beforeEach(() => {
  installDevMock();
  render(
    <ConfirmProvider>
      <ModelLibrary models={MODELS} error={null} />
    </ConfirmProvider>,
  );
});

test("says what each model needs, or its file size while that is unknown", () => {
  expect(screen.getByRole("button", { name: /^Small/ })).toHaveTextContent("needs 6.0 GiB");
  expect(screen.getByRole("button", { name: /^Unknown/ })).toHaveTextContent("6.0 GB file");
});

test("can hide what is too big for the card", async () => {
  await userEvent.click(screen.getByRole("checkbox", { name: "Hide 1 too big for the card" }));
  expect(screen.queryByRole("button", { name: /^Huge/ })).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: /^Unknown/ })).toBeInTheDocument();
});

test("opening a model shows what can be done with it", async () => {
  const bar = screen.getByRole("button", { name: /^Small/ });
  expect(screen.queryByRole("button", { name: "Delete" })).not.toBeInTheDocument();
  await userEvent.click(bar);
  const row = within(bar.closest("li") as HTMLElement);
  expect(row.getByRole("button", { name: /rename/ })).toBeInTheDocument();
  expect(row.getByRole("button", { name: /Delete/ })).toBeInTheDocument();
});
