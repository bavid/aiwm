import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { enqueueDownload, listDownloads, listModels, type ModelStack } from "../../lib/ipc";
import { useStackInstaller } from "./useStackInstaller";

vi.mock("../../lib/ipc", async (original) => ({
  ...(await original<typeof import("../../lib/ipc")>()),
  listDownloads: vi.fn(),
  listModels: vi.fn(),
  enqueueDownload: vi.fn(),
}));

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const STACKS = [
  { id: "flux", label: "FLUX", members: [{ id: "m1", name: "base", sha256: "aa", size_bytes: 10 }] },
] as unknown as ModelStack[];

test("Install stops saying Starting… even when the queue reads the same as before", async () => {
  vi.mocked(listModels).mockResolvedValue([]);
  vi.mocked(listDownloads).mockResolvedValue([]);
  vi.mocked(enqueueDownload).mockResolvedValue({ id: "d1" } as never);
  const { result } = renderHook(() => useStackInstaller(STACKS));
  await act(() => vi.advanceTimersByTimeAsync(0));

  await act(() => result.current.install(STACKS[0]));
  await act(() => vi.advanceTimersByTimeAsync(5000));
  expect(enqueueDownload).toHaveBeenCalledOnce();
  expect(result.current.starting.has("flux")).toBe(false);
});
