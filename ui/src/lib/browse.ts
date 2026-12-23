import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { humanize } from "./errors";
import { isInBrowser, uploadFile } from "./transport";

/** Whether a Tauri IPC bridge is present — the app itself, or the dev mock
 *  (which installs one). A plain browser tab has none. */
function hasTauriBridge(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Opens the OS folder picker and hands the chosen path to `set`. Resolves to
 *  `null` when a folder was picked, the picker was cancelled, or there is no
 *  Tauri at all (a plain browser tab — the user types the path instead); to a
 *  sentence saying why when the picker itself failed, for the caller to show. */
export async function browseForDirectory(set: (path: string) => void): Promise<string | null> {
  if (!hasTauriBridge()) return null;
  try {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string") set(picked);
    return null;
  } catch (e) {
    return `Could not open the folder picker: ${humanize(e)}`;
  }
}

/** What a file picker offers. */
export interface FileKind {
  name: string;
  /** Without the dot. */
  extensions: string[];
}

const IMAGES: FileKind = { name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] };

/** Lets the user pick one file and hands its path on the core's computer to
 *  `set` — in the browser the file is sent there first. Resolves like
 *  {@link browseForDirectory}: `null`, or why it failed. */
export async function browseForFile(
  kind: FileKind,
  set: (path: string) => void,
): Promise<string | null> {
  if (!hasTauriBridge() && !isInBrowser()) return null;
  try {
    const picked = isInBrowser()
      ? await pickAndUpload(kind)
      : await open({ multiple: false, filters: [kind] });
    if (typeof picked === "string") set(picked);
    return null;
  } catch (e) {
    return `Could not open the file: ${humanize(e)}`;
  }
}

/** Lets the user pick any number of files; resolves to their paths on the
 *  core's computer, none when cancelled. */
export async function browseForFiles(kind: FileKind): Promise<string[]> {
  if (isInBrowser()) {
    const paths: string[] = [];
    for (const file of await pickFiles(kind, true)) paths.push(await uploadFile(file));
    return paths;
  }
  if (!hasTauriBridge()) return [];
  const picked = await open({ multiple: true, filters: [kind] });
  return picked === null ? [] : [picked].flat();
}

async function pickAndUpload(kind: FileKind): Promise<string | null> {
  const [file] = await pickFiles(kind, false);
  return file ? uploadFile(file) : null;
}

/** The browser's own file dialog; empty when cancelled. */
function pickFiles(kind: FileKind, isMultiple: boolean): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = isMultiple;
    input.accept = kind.extensions.map((e) => `.${e}`).join(",");
    input.onchange = () => resolve([...(input.files ?? [])]);
    input.oncancel = () => resolve([]);
    input.click();
  });
}

/** {@link browseForFile} for one image. */
export const browseForImage = (set: (path: string) => void) => browseForFile(IMAGES, set);

/** {@link browseForDirectory} with its failure kept as state: `pick()` opens
 *  the picker, `error` says why the last attempt failed (cleared on retry). */
export function useFolderPicker(onPicked: (path: string) => void): {
  pick: () => void;
  error: string | null;
} {
  const [error, setError] = useState<string | null>(null);
  const pick = () => {
    setError(null);
    void browseForDirectory(onPicked).then(setError);
  };
  return { pick, error };
}

/** Shows `path` in the system file manager. Resolves to `null` on success,
 *  or to a sentence saying why it could not be opened — callers show it
 *  rather than failing silently. */
export async function openFolder(path: string): Promise<string | null> {
  if (isInBrowser()) return `The folder is on the computer that runs AIWM: ${path}`;
  try {
    await revealItemInDir(path);
    return null;
  } catch (e) {
    return `Could not open ${path}: ${humanize(e)}`;
  }
}
