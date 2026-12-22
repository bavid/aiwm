import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { createPolledStore } from "./polled-store";

const flush = () => vi.advanceTimersByTimeAsync(0);

describe("polled store", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  test("two subscribers to one key share a single request per interval", async () => {
    const store = createPolledStore();
    const fetcher = vi.fn(async () => [1]);
    store.subscribe("models", { fetcher, intervalMs: 1000, onChange: () => {} });
    store.subscribe("models", { fetcher, intervalMs: 1000, onChange: () => {} });
    await flush();
    expect(fetcher).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(1000);
    expect(fetcher).toHaveBeenCalledTimes(2);
  });

  test("polls at the fastest interval anyone asks for, and slows down after they leave", async () => {
    const store = createPolledStore();
    const fetcher = vi.fn(async () => 1);
    store.subscribe("k", { fetcher, intervalMs: 5000, onChange: () => {} });
    const leaveFast = store.subscribe("k", { fetcher, intervalMs: 1000, onChange: () => {} });
    await vi.advanceTimersByTimeAsync(2000);
    expect(fetcher).toHaveBeenCalledTimes(3);

    leaveFast();
    await vi.advanceTimersByTimeAsync(4000);
    expect(fetcher).toHaveBeenCalledTimes(3);
  });

  test("joining with a shorter interval refreshes an answer that is too old for it", async () => {
    const store = createPolledStore();
    const fetcher = vi.fn(async () => 1);
    store.subscribe("k", { fetcher, intervalMs: 60_000, onChange: () => {} });
    await vi.advanceTimersByTimeAsync(10_000);
    store.subscribe("k", { fetcher, intervalMs: 4000, onChange: () => {} });
    expect(fetcher).toHaveBeenCalledTimes(2);
  });

  test("stops polling when the last subscriber leaves", async () => {
    const store = createPolledStore();
    const fetcher = vi.fn(async () => 1);
    const leave = store.subscribe("k", { fetcher, intervalMs: 1000, onChange: () => {} });
    await flush();
    leave();
    await vi.advanceTimersByTimeAsync(5000);
    expect(fetcher).toHaveBeenCalledTimes(1);
  });

  test("an unchanged answer keeps its identity and notifies nobody", async () => {
    const store = createPolledStore();
    const onChange = vi.fn();
    store.subscribe("k", { fetcher: async () => [{ id: "a" }], intervalMs: 1000, onChange });
    await flush();
    const first = store.read("k").data;
    onChange.mockClear();

    await vi.advanceTimersByTimeAsync(1000);
    expect(store.read("k").data).toBe(first);
    expect(onChange).not.toHaveBeenCalled();
  });

  test("keeps the last good data beside an error, and clears the error on recovery", async () => {
    const store = createPolledStore();
    const fetcher = vi
      .fn<() => Promise<string>>()
      .mockResolvedValueOnce("good")
      .mockRejectedValueOnce("core is down")
      .mockResolvedValue("good");
    store.subscribe("k", { fetcher, intervalMs: 1000, onChange: () => {} });
    await vi.advanceTimersByTimeAsync(1000);
    expect(store.read("k")).toEqual({ data: "good", error: "core is down" });

    await vi.advanceTimersByTimeAsync(1000);
    expect(store.read("k")).toEqual({ data: "good", error: null });
  });

  test("a request started before a refetch cannot overwrite the refetched answer", async () => {
    const store = createPolledStore();
    let answerOld: (v: string) => void = () => {};
    const fetcher = vi
      .fn<() => Promise<string>>()
      .mockImplementationOnce(() => new Promise((r) => (answerOld = r)))
      .mockResolvedValueOnce("after the change");
    store.subscribe("k", { fetcher, intervalMs: 60_000, onChange: () => {} });
    store.refetch("k");
    await flush();
    answerOld("before the change");
    await flush();
    expect(store.read("k").data).toBe("after the change");
  });
});
