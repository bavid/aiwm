/** What a subscriber sees: the last good answer, and why the latest request
 *  failed (`null` once one succeeds again). */
export type PolledSnapshot<T> = { data: T | null; error: string | null };

type Subscription<T> = {
  fetcher: () => Promise<T>;
  intervalMs: number;
  onChange: () => void;
};

type Entry = {
  snapshot: PolledSnapshot<unknown>;
  /** The snapshot's data as JSON, to recognise an unchanged answer. */
  json: string | undefined;
  subscriptions: Set<Subscription<unknown>>;
  timer: ReturnType<typeof setInterval> | null;
  timerMs: number;
  /** Number of the newest request, and of the newest one that has landed. */
  requested: number;
  landed: number;
  /** When the newest request was sent (`Date.now()`). */
  requestedAt: number;
};

const EMPTY: PolledSnapshot<never> = { data: null, error: null };

/** Polling shared by key: however many components ask for the model list, the
 *  core gets one request per interval — the shortest anyone asked for. An
 *  answer equal to the last one keeps its identity, so a quiet poll renders
 *  nothing. An entry lives as long as it has subscribers. */
export function createPolledStore() {
  const entries = new Map<string, Entry>();

  const publish = (entry: Entry, snapshot: PolledSnapshot<unknown>) => {
    entry.snapshot = snapshot;
    for (const s of [...entry.subscriptions]) s.onChange();
  };

  const request = async (entry: Entry) => {
    const [subscription] = entry.subscriptions;
    if (!subscription) return;
    entry.requested += 1;
    entry.requestedAt = Date.now();
    const id = entry.requested;
    // A slow old request must not overwrite a newer answer.
    const isStale = () => id <= entry.landed || entry.subscriptions.size === 0;
    try {
      const data = await subscription.fetcher();
      if (isStale()) return;
      entry.landed = id;
      const json = JSON.stringify(data);
      const isSame = entry.json !== undefined && json === entry.json;
      if (isSame && entry.snapshot.error === null) return;
      entry.json = json;
      publish(entry, { data: isSame ? entry.snapshot.data : data, error: null });
    } catch (e) {
      if (isStale()) return;
      entry.landed = id;
      const error = String(e);
      if (entry.snapshot.error !== error) publish(entry, { data: entry.snapshot.data, error });
    }
  };

  const reschedule = (entry: Entry) => {
    const intervals = [...entry.subscriptions].map((s) => s.intervalMs);
    const next = intervals.length > 0 ? Math.min(...intervals) : 0;
    if (next === entry.timerMs) return;
    if (entry.timer !== null) clearInterval(entry.timer);
    entry.timerMs = next;
    entry.timer = next > 0 ? setInterval(() => void request(entry), next) : null;
  };

  return {
    read<T>(key: string): PolledSnapshot<T> {
      return (entries.get(key)?.snapshot ?? EMPTY) as PolledSnapshot<T>;
    },

    /** Starts (or joins) the poll for `key`; returns the unsubscribe. */
    subscribe<T>(key: string, subscription: Subscription<T>): () => void {
      let entry = entries.get(key);
      if (!entry) {
        entry = {
          snapshot: EMPTY,
          json: undefined,
          subscriptions: new Set(),
          timer: null,
          timerMs: 0,
          requested: 0,
          landed: 0,
          requestedAt: 0,
        };
        entries.set(key, entry);
      }
      const joined = entry;
      joined.subscriptions.add(subscription);
      // Joining a slower poll must not mean waiting for its next turn.
      if (Date.now() - joined.requestedAt >= subscription.intervalMs) void request(joined);
      reschedule(joined);

      return () => {
        joined.subscriptions.delete(subscription);
        reschedule(joined);
        if (joined.subscriptions.size === 0 && entries.get(key) === joined) entries.delete(key);
      };
    },

    /** Asks again now, e.g. after a change. Requests already under way are
     *  answers from before it, so they are dropped. Resolves once this request
     *  has been answered (or has failed), even if the answer is unchanged. */
    async refetch(key: string): Promise<void> {
      const entry = entries.get(key);
      if (!entry) return;
      entry.landed = entry.requested;
      await request(entry);
    },
  };
}

export const polledStore = createPolledStore();
