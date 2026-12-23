/** Document models: what to read out of a document, the documents with their
 *  confirmed values, and training a small model on them. */
import type { Job } from "./ipc";
import { invoke } from "./transport";

export type FieldKind = "text" | "number" | "date" | "yes_no" | "rows";

export interface DocField {
  /** Name in the JSON: a-z, 0-9 and _. */
  key: string;
  label: string;
  kind: FieldKind;
  required: boolean;
  /** Tells the model what belongs here. */
  hint: string;
  /** Columns of a `rows` field. */
  columns?: DocField[];
}

export interface DocTemplateBody {
  name: string;
  instruction: string;
  fields: DocField[];
}

export interface DocTemplate {
  id: string;
  template: DocTemplateBody;
  documents: number;
  verified_for_training: number;
  verified_for_testing: number;
}

/** A model that can be trained. */
export interface DocBase {
  id: string;
  name: string;
  /** Still to download before the first training. */
  missing_bytes: number;
  vram_mb: number;
}

export interface DocOverview {
  templates: DocTemplate[];
  /** The built-in template to start from. */
  invoice: DocTemplateBody;
  bases: DocBase[];
  is_trainer_ready: boolean;
  min_verified: number;
}

export interface DocItem {
  id: string;
  file_name: string;
  /** Has values, from a model or typed. */
  is_read: boolean;
  read_by: string | null;
  problems: number;
  /** Why the last reading failed. */
  error: string | null;
  for_testing: boolean;
  verified_at: string | null;
  /** The user has changed what the model read. */
  is_edited: boolean;
}

export type JsonValue = string | number | boolean | null | JsonValue[] | JsonObject;
export type JsonObject = { [key: string]: JsonValue };

export interface DocProblem {
  /** `net_total`, or `items.2.quantity` for the third row. */
  path: string;
  message: string;
}

export interface DocItemDetail extends DocItem {
  text: string;
  values: JsonObject;
  problems_found: DocProblem[];
  /** Whether its template can be written as an XRechnung. */
  can_export: boolean;
}

export interface DocScore {
  model_id: string;
  model_name: string;
  fields_right: number;
  fields_total: number;
  docs_right: number;
  docs_total: number;
  created_at: string;
}

export interface DocsAdded {
  added: string[];
  skipped: { file_name: string; reason: string }[];
}

export type DocJobRequest =
  | { kind: "read"; model_id: string; item_ids: string[] }
  | { kind: "test"; model_id: string }
  | { kind: "train"; base: string };

export const docOverview = () => invoke<DocOverview>("doc_overview");
export const createDocTemplate = (body: DocTemplateBody) =>
  invoke<DocTemplate>("create_doc_template", { body });
export const updateDocTemplate = (id: string, body: DocTemplateBody) =>
  invoke<DocTemplate | null>("update_doc_template", { id, body });
export const deleteDocTemplate = (id: string) => invoke<void>("delete_doc_template", { id });
export const docItems = (id: string) => invoke<DocItem[]>("doc_items", { id });
export const addDocItems = (id: string, paths: string[]) =>
  invoke<DocsAdded>("add_doc_items", { id, body: { paths } });
export const docScores = (id: string) => invoke<DocScore[]>("doc_scores", { id });
export const startDocJob = (id: string, body: DocJobRequest) =>
  invoke<Job>("start_doc_job", { id, body });
export const docItem = (id: string) => invoke<DocItemDetail | null>("doc_item", { id });
export const saveDocValues = (id: string, values: JsonObject, isVerified: boolean) =>
  invoke<DocItemDetail | null>("save_doc_values", {
    id,
    body: { values, is_verified: isVerified },
  });
export const deleteDocItem = (id: string) => invoke<void>("delete_doc_item", { id });
export const docXRechnung = (id: string) =>
  invoke<{ file_name: string; xml: string; path: string } | null>("doc_xrechnung", { id });

/** The document job of a template that waits or runs, if any. */
export function activeDocJob(jobs: Job[], templateId: string): Job | null {
  return (
    jobs.find(
      (j) =>
        j.job_type.startsWith("document_") &&
        !["completed", "failed", "cancelled"].includes(j.state) &&
        (j.params as { template_id?: string } | null)?.template_id === templateId,
    ) ?? null
  );
}

export interface DocProgress {
  phase: "downloading" | "training" | "writing" | "reading";
  done: number;
  of: number;
}

/** How far a document job is; `null` before it has said so. */
export function docProgress(job: Job): DocProgress | null {
  try {
    return job.result ? (JSON.parse(job.result) as DocProgress) : null;
  } catch {
    return null;
  }
}
