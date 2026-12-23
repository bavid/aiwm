import { afterEach, describe, expect, it, vi } from "vitest";
import ipcSource from "./ipc.ts?raw";
import { WEB_ROUTES } from "./web-routes";
import { invoke, enableWebTransport, webRequest } from "./transport";

describe("webRequest", () => {
  it("fills the path and sends the rest as JSON in the core's spelling", () => {
    const { url, init } = webRequest("set_character_portrait", { id: "a/b", jobId: null });
    expect(url).toBe("/characters/a%2Fb/portrait");
    expect(init.method).toBe("PUT");
    // `null` means "remove it" and has to arrive.
    expect(init.body).toBe('{"job_id":null}');
  });

  it("sends a whole body as it is", () => {
    const { url, init } = webRequest("create_scene", { storyId: "s", body: { theTitle: "x" } });
    expect(url).toBe("/stories/s/scenes");
    expect(init.body).toBe('{"theTitle":"x"}');
  });

  it("puts the arguments of a GET or a plain DELETE into the query", () => {
    expect(webRequest("list_jobs", { states: ["queued", "running"], limit: null }).url).toBe(
      "/jobs?states=queued%2Crunning",
    );
    expect(webRequest("registry_search", { params: { q: "a b", gguf: undefined } }).url).toBe(
      "/registry/search?q=a+b",
    );
    const del = webRequest("delete_training_run", { id: "r", purge: true });
    expect(del).toEqual({ url: "/training/runs/r?purge=true", init: { method: "DELETE" } });
  });

  it("sends no body where there is none to send", () => {
    expect(webRequest("benchmark_model", { id: "m", body: null }).init).toEqual({ method: "POST" });
  });

  it("has an address for every command the interface uses", () => {
    const used = [...ipcSource.matchAll(/invoke(?:<[^(]*>)?\(\s*"(\w+)"/g)].map((m) => m[1]);
    // These two hand over a file and go through a download instead.
    const viaDownload = ["save_job_output", "export_backup"];
    expect(used.length).toBeGreaterThan(150);
    expect(used.filter((c) => !(c in WEB_ROUTES) && !viaDownload.includes(c))).toEqual([]);
  });
});

describe("invoke in the browser", () => {
  afterEach(() => vi.unstubAllGlobals());

  const answer = (status: number, body?: string) => {
    enableWebTransport();
    vi.stubGlobal("fetch", vi.fn(async () => new Response(body ?? null, { status })));
  };

  it("unwraps, and reads a missing thing as null", async () => {
    answer(200, '{"cancelled":true}');
    expect(await invoke("cancel_job", { id: "1" })).toBe(true);
    answer(404, '{"error":"no such job"}');
    expect(await invoke("job_detail", { id: "1" })).toBeNull();
    answer(204);
    expect(await invoke("delete_job", { id: "1" })).toBeUndefined();
  });

  it("fails with the core's own sentence", async () => {
    answer(400, '{"error":"configuration error: too small"}');
    await expect(invoke("get_config")).rejects.toThrow("configuration error: too small");
  });
});
