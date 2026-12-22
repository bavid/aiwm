import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useModels } from "../lib/hooks";
import * as ipc from "../lib/ipc";
import { ViewPanel } from "./ViewPanel";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

function ModelCount() {
  const { data } = useModels();
  return <p>{data ? `${data.length} models` : "loading"}</p>;
}

test("a view polls only while it is on screen, and keeps its last answer", async () => {
  const list = vi.spyOn(ipc, "listModels").mockResolvedValue([]);
  const view = (isActive: boolean) => (
    <ViewPanel isActive={isActive}>
      <ModelCount />
    </ViewPanel>
  );

  const { rerender } = render(view(false));
  await act(() => vi.advanceTimersByTimeAsync(10_000));
  expect(list).not.toHaveBeenCalled();

  rerender(view(true));
  await act(() => vi.advanceTimersByTimeAsync(3000));
  expect(list).toHaveBeenCalledTimes(2);

  rerender(view(false));
  await act(() => vi.advanceTimersByTimeAsync(10_000));
  expect(list).toHaveBeenCalledTimes(2);
  expect(screen.getByText("0 models")).toBeInTheDocument();
});
