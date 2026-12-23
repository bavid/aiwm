/** One way to the core for the whole interface: Tauri IPC in the desktop app,
 *  HTTP when the core itself serves the page to a browser (Linux server,
 *  Docker). `main.tsx` decides which one at start. */
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { NULL_WHEN_MISSING, UNWRAP, WEB_ROUTES, WHOLE_PAYLOAD, type WebCommand } from "./web-routes";

type Args = Record<string, unknown>;

const RECONNECT_MS = 3000;

let isWeb = false;

/** Talk to the server this page came from instead of a desktop shell. */
export function enableWebTransport(): void {
  isWeb = true;
}

/** Whether the page runs in a browser, away from the core's computer. */
export const isInBrowser = () => isWeb;

/** Base of the URLs that images, audio and video load from. */
export const coreUrl = (port: number) => (isWeb ? "" : `http://127.0.0.1:${port}`);

/** Base of the core's WebSocket addresses. */
export const coreSocketUrl = (port: number) =>
  isWeb ? window.location.origin.replace(/^http/, "ws") : `ws://127.0.0.1:${port}`;

export function invoke<T>(command: string, args?: Args): Promise<T> {
  return isWeb ? webInvoke<T>(command, args ?? {}) : tauriInvoke<T>(command, args);
}

const snake = (s: string) => s.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);

/** The HTTP request that stands for one command. */
export function webRequest(command: string, args: Args): { url: string; init: RequestInit } {
  if (!(command in WEB_ROUTES)) throw new Error(`${command} is not available in the browser`);
  const [method, template] = WEB_ROUTES[command as WebCommand].split(" ");
  const rest = new Map(Object.entries(args));
  const path = template.replace(/\{(\w+)\}/g, (_, name: string) => {
    const value = rest.get(name);
    rest.delete(name);
    return encodeURIComponent(String(value));
  });
  // The HTTP route names the engine by its model, the IPC command by `id`.
  if (command === "detach_engine") {
    rest.set("model_id", rest.get("id"));
    rest.delete("id");
  }

  const whole = WHOLE_PAYLOAD.find((name) => rest.has(name));
  const payload = whole
    ? rest.get(whole)
    : rest.size > 0
      ? Object.fromEntries([...rest].map(([k, v]) => [snake(k), v]))
      : null;
  const isInQuery = method === "GET" || (method === "DELETE" && !whole);
  if (payload == null) return { url: path, init: { method } };
  if (isInQuery) return { url: `${path}${queryOf(payload as Args)}`, init: { method } };
  return {
    url: path,
    init: {
      method,
      headers: { "content-type": "application/json" },
      body: JSON.stringify(payload),
    },
  };
}

function queryOf(params: Args): string {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value == null) continue;
    query.set(key, Array.isArray(value) ? value.join(",") : String(value));
  }
  const text = query.toString();
  return text ? `?${text}` : "";
}

async function webInvoke<T>(command: string, args: Args): Promise<T> {
  const { url, init } = webRequest(command, args);
  let response: Response;
  try {
    response = await fetch(url, init);
  } catch {
    throw new Error("AIWM does not answer. Is it still running?");
  }
  if (response.status === 404 && NULL_WHEN_MISSING.has(command)) return null as T;
  if (!response.ok) throw new Error(await errorText(response));
  if (response.status === 204) return undefined as T;
  const value: unknown = await response.json();
  const field = UNWRAP[command as WebCommand];
  return (field ? (value as Args)[field] : value) as T;
}

async function errorText(response: Response): Promise<string> {
  const text = await response.text();
  try {
    const { error } = JSON.parse(text) as { error?: unknown };
    if (typeof error === "string") return error;
  } catch {
    // Not JSON: a rejected body or a proxy's own page.
  }
  return text.slice(0, 300) || `AIWM answered with ${response.status}`;
}

/** Calls `onReading` for every telemetry reading until the returned function
 *  is called. */
export function subscribeTelemetry<T>(onReading: (reading: T) => void): () => void {
  if (!isWeb) {
    const unlisten = listen<T>("telemetry", (e) => onReading(e.payload));
    return () => void unlisten.then((stop) => stop());
  }
  let socket: WebSocket | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let isStopped = false;
  const connect = () => {
    socket = new WebSocket(`${coreSocketUrl(0)}/ws`);
    socket.onmessage = (e) => onReading(JSON.parse(String(e.data)) as T);
    socket.onclose = () => {
      if (!isStopped) retry = setTimeout(connect, RECONNECT_MS);
    };
  };
  connect();
  return () => {
    isStopped = true;
    clearTimeout(retry);
    socket?.close();
  };
}

/** Saves `text` as a file on this computer, from the browser. */
export function saveText(text: string, name: string): void {
  const url = URL.createObjectURL(new Blob([text]));
  saveFromUrl(url, name);
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** Sends a file from this computer to the core and resolves to the path it
 *  has there. */
export async function uploadFile(file: File): Promise<string> {
  const response = await fetch(`/uploads/${encodeURIComponent(file.name)}`, {
    method: "POST",
    headers: { "content-type": "application/octet-stream" },
    body: file,
  });
  if (!response.ok) throw new Error(await errorText(response));
  return ((await response.json()) as { path: string }).path;
}

/** Lets the browser save what `url` answers with. */
export function saveFromUrl(url: string, name: string): void {
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
}
