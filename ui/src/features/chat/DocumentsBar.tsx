import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { browseForFile } from "../../lib/browse";
import { humanize } from "../../lib/errors";
import { useDocuments } from "../../lib/hooks";
import { attachDocument, deleteDocument } from "../../lib/ipc";

/** Documents attached to the active session ground the model's answers via
 *  lexical (keyword) search — no embedding model, see the scoping notes.
 *  Attaching is session-scoped: switch sessions and this bar switches with
 *  it, same as the rest of the conversation. */
export function DocumentsBar({ sessionId }: { sessionId: string | null }) {
  const { data: documents } = useDocuments(sessionId);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const attachId = useId();

  if (!sessionId) return null;

  const attach = async () => {
    setError(null);
    let picked: string | null = null;
    const kind = { name: "Text documents", extensions: ["txt", "md"] };
    setError(await browseForFile(kind, (path) => (picked = path)));
    if (!picked) return;

    setBusy(true);
    try {
      await attachDocument(sessionId, picked);
    } catch (err) {
      setError(humanize(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string) => {
    setError(null);
    try {
      await deleteDocument(id);
    } catch (err) {
      setError(humanize(err));
    }
  };

  const docs = documents ?? [];

  return (
    <div className="chat__docs">
      {docs.map((d) => (
        <span key={d.id} className="chat__doc-chip">
          {d.name}
          <button
            type="button"
            className="chat__doc-remove"
            onClick={() => remove(d.id)}
            aria-label={`Remove ${d.name}`}
          >
            ×
          </button>
        </span>
      ))}
      <button id={attachId} type="button" className="chat__doc-attach" onClick={attach} disabled={busy}>
        {busy ? "Adding…" : "+ Attach document"}
      </button>
      <HelpHint area="chat" setting="documents" describes={attachId} />
      {error && <span className="error-text">{error}</span>}
    </div>
  );
}
