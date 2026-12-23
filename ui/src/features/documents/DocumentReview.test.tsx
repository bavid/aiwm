import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DocItemDetail, DocTemplateBody, JsonObject } from "../../lib/doc-models";
import * as api from "../../lib/doc-models";
import { DocumentReview } from "./DocumentReview";

vi.mock("../../lib/doc-models", async (original) => ({
  ...(await original<typeof api>()),
  docItem: vi.fn(),
  saveDocValues: vi.fn(),
  docXRechnung: vi.fn(),
}));

const TEMPLATE: DocTemplateBody = {
  name: "T",
  instruction: "",
  fields: [{ key: "number", label: "Number", kind: "text", required: true, hint: "" }],
};

const item = (values: JsonObject, more: Partial<DocItemDetail> = {}): DocItemDetail => ({
  id: "d1",
  file_name: "a.pdf",
  is_read: true,
  read_by: "M",
  problems: 0,
  error: null,
  for_testing: false,
  verified_at: null,
  is_edited: false,
  text: "Number 7",
  values,
  problems_found: [],
  can_export: true,
  ...more,
});

const page = (more: Partial<Parameters<typeof DocumentReview>[0]> = {}) => (
  <DocumentReview
    itemId="d1"
    template={TEMPLATE}
    readState="1"
    isAwaitingModel={false}
    jsonDraft={null}
    onJsonDraft={() => {}}
    onSaved={() => {}}
    {...more}
  />
);

const type = (value: string) => {
  const input = screen.getByRole("textbox", { name: /Number/ });
  fireEvent.change(input, { target: { value } });
  fireEvent.blur(input);
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.docItem).mockResolvedValue(item({ number: "7" }));
  vi.mocked(api.saveDocValues).mockImplementation(async (_id, values, isVerified) =>
    item(values, { verified_at: isVerified ? "2026" : null }),
  );
});

describe("DocumentReview", () => {
  it("saves a correction and confirms it", async () => {
    render(page());
    await screen.findByDisplayValue("7");
    type("8");
    fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
    await screen.findByText("Confirmed.");
    expect(vi.mocked(api.saveDocValues).mock.calls).toEqual([
      ["d1", { number: "8" }, false],
      ["d1", { number: "8" }, true],
    ]);
  });

  it("shows what a job has just read", async () => {
    const { rerender } = render(page());
    await screen.findByDisplayValue("7");
    vi.mocked(api.docItem).mockResolvedValue(item({ number: "9" }));
    rerender(page({ readState: "2" }));
    await screen.findByDisplayValue("9");
  });

  it("does not let an older answer undo a correction", async () => {
    const { rerender } = render(page());
    await screen.findByDisplayValue("7");
    let answer: (found: DocItemDetail) => void = () => {};
    vi.mocked(api.docItem).mockReturnValue(new Promise((resolve) => (answer = resolve)));
    rerender(page({ readState: "2" }));
    await waitFor(() => expect(api.docItem).toHaveBeenCalledTimes(2));
    type("8");
    answer(item({ number: "7" }));
    await waitFor(() => expect(api.saveDocValues).toHaveBeenCalled());
    expect(screen.getByDisplayValue("8")).toBeTruthy();
  });

  it("neither confirms nor exports while JSON is not applied or the model is reading", async () => {
    vi.mocked(api.docItem).mockResolvedValue(item({ number: "7" }, { verified_at: "2026" }));
    const { rerender } = render(page({ jsonDraft: "{" }));
    const isDisabled = async (name: string) =>
      (await screen.findByRole("button", { name })).hasAttribute("disabled");
    expect(await isDisabled("Confirm again")).toBe(true);
    expect(await isDisabled("Save as XRechnung")).toBe(true);
    rerender(page({ isAwaitingModel: true }));
    expect(await isDisabled("Confirm again")).toBe(true);
    rerender(page());
    expect(await isDisabled("Save as XRechnung")).toBe(false);
  });

  it("does not export when the last change could not be saved", async () => {
    vi.mocked(api.docItem).mockResolvedValue(item({ number: "7" }, { verified_at: "2026" }));
    vi.mocked(api.saveDocValues).mockRejectedValue(new Error("disk full"));
    render(page());
    await screen.findByDisplayValue("7");
    type("8");
    fireEvent.click(screen.getByRole("button", { name: "Save as XRechnung" }));
    await screen.findByText(/disk full/);
    expect(api.docXRechnung).not.toHaveBeenCalled();
  });
});
