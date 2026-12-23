import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { enqueueDownload, type RecommendCandidate } from "../../lib/ipc";
import { SuggestionCard } from "./SuggestionCard";

vi.mock("../../lib/ipc", async (original) => ({
  ...(await original<typeof import("../../lib/ipc")>()),
  enqueueDownload: vi.fn(),
}));

const candidate: RecommendCandidate = {
  id: "x/Model-GGUF",
  why: "matches",
  downloads: 18_442,
  likes: 10,
  last_modified: "2026-03-01",
  param_count: null,
  format: "gguf",
  gated: false,
  tags: [],
  fit: { level: "green" },
  file: {
    path: "sub/model-Q4_K_M.gguf",
    size_bytes: 5_000_000_000,
    quant: "Q4_K_M",
    sha256: "ab",
    download_url: "https://huggingface.co/x/Model-GGUF/resolve/r1/sub/model-Q4_K_M.gguf",
    revision: "r1",
    model_type: "chat",
    family: null,
    vram_mb: 6000,
  },
  llm_ranked: false,
};

describe("SuggestionCard", () => {
  beforeEach(() => {
    vi.mocked(enqueueDownload).mockReset();
  });

  it("downloads exactly the file that was found to fit", async () => {
    vi.mocked(enqueueDownload).mockResolvedValue(undefined as never);
    render(<SuggestionCard candidate={candidate} roles={["chat", "coding"]} />);
    await userEvent.click(screen.getByRole("button", { name: "Download" }));
    expect(enqueueDownload).toHaveBeenCalledWith(
      expect.objectContaining({
        url: candidate.file.download_url,
        model_type: "chat",
        sha256: "ab",
        roles: ["chat", "coding"],
      }),
    );
    expect(await screen.findByRole("button", { name: "Queued ✓" })).toBeDisabled();
  });

  it("says why a download was refused and lets you try again", async () => {
    vi.mocked(enqueueDownload).mockImplementation(async () => {
      throw "offline mode is on";
    });
    render(<SuggestionCard candidate={candidate} />);
    await userEvent.click(screen.getByRole("button", { name: "Download" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/offline/i);
    expect(screen.getByRole("button", { name: "Download" })).toBeEnabled();
  });

  it("sends you to the licence instead of failing a gated download", () => {
    render(<SuggestionCard candidate={{ ...candidate, gated: true }} />);
    expect(screen.queryByRole("button", { name: "Download" })).toBeNull();
    expect(screen.getByRole("link", { name: /accept licence/i })).toHaveAttribute(
      "href",
      "https://huggingface.co/x/Model-GGUF",
    );
  });
});
