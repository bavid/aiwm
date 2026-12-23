import { act, renderHook } from "@testing-library/react";
import { type ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useStories, ViewActiveContext } from "./hooks";
import { listStories } from "./ipc";

vi.mock("./ipc", async (original) => ({
  ...(await original<typeof import("./ipc")>()),
  listStories: vi.fn(),
}));

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const flush = () => act(() => vi.advanceTimersByTimeAsync(0));

test("a failed request on returning to a view keeps the last answer", async () => {
  let isActive = true;
  const wrapper = ({ children }: { children: ReactNode }) => (
    <ViewActiveContext value={isActive}>{children}</ViewActiveContext>
  );
  const stories = [{ id: "s1", title: "The Salt Road" }];
  vi.mocked(listStories).mockResolvedValueOnce(stories as never);
  const { result, rerender } = renderHook(() => useStories(), { wrapper });
  await flush();
  expect(result.current.data).toEqual(stories);

  isActive = false;
  rerender();
  vi.mocked(listStories).mockRejectedValue(new Error("busy"));
  isActive = true;
  rerender();
  await flush();
  expect(result.current.error).toContain("busy");
  expect(result.current.data).toEqual(stories);
});
