import { useEffect, useId, useMemo, useRef, useState } from "react";
import { ChatSessionSidebar } from "../../components/ChatSessionSidebar";
import { CompareModels } from "../../components/CompareModels";
import { HelpHint } from "../../components/HelpHint";
import { useAbout, useModels, useRuntimes, useSessions } from "../../lib/hooks";
import { cancelJob } from "../../lib/ipc";
import { ChatTurn } from "./ChatTurn";
import { DocumentsBar } from "./DocumentsBar";
import { PersonaControls } from "./personas/PersonaControls";
import { useConversation } from "./use-conversation";
import "./chat.css";

export function Chat() {
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [modelId, setModelId] = useState("auto");
  const [prompt, setPrompt] = useState("");
  const [compareOpen, setCompareOpen] = useState(false);
  const logRef = useRef<HTMLDivElement>(null);
  const ids = useId();
  const personaWrapId = `${ids}-persona`;
  const modelPickId = `${ids}-model`;
  const compareId = `${ids}-compare`;
  const composerId = `${ids}-composer`;
  const sidebarId = `${ids}-sidebar`;

  const { data: models } = useModels();
  const { data: runtimes } = useRuntimes();
  const port = useAbout()?.core_api_port ?? null;
  const { data: sessions, refetch: refetchSessions } = useSessions("chat");
  const session = sessions?.find((s) => s.id === sessionId) ?? null;
  const chatModels = (models ?? []).filter((m) => m.roles.includes("chat"));
  const hasChatModel = chatModels.length > 0;
  const llama = (runtimes ?? []).find((r) => r.id === "llamacpp");
  const llamaReady = !llama || !(llama.detail ?? "").includes("not installed");
  const modelNames = useMemo(() => new Map((models ?? []).map((m) => [m.id, m.name])), [models]);

  const { turns, isAnswering, error, send, remove } = useConversation(sessionId, modelNames);

  useEffect(() => {
    const log = logRef.current;
    if (log) log.scrollTop = log.scrollHeight;
  }, [turns]);

  const submit = async () => {
    const text = prompt.trim();
    if (!text || isAnswering) return;
    const model = chatModels.find((m) => m.id === modelId) ?? null;
    if (await send(text, model)) setPrompt("");
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void submit();
    }
  };

  return (
    <div className="chat-page">
      <div className="chat-page__sidebar" id={sidebarId}>
        <ChatSessionSidebar
          activeId={sessionId}
          onChange={setSessionId}
          sessions={sessions}
          onRefetch={refetchSessions}
        />
        <p className="chat-page__sidebar-hint">
          <HelpHint area="chat" setting="sessions" describes={sidebarId} />
        </p>
      </div>
      <div className="chat">
        <div className="chat__head">
          {/* Keyed by the chat: switching chats must not leave the previous
              one's persona sitting in the chip while the new one resolves. */}
          <span className="chat__head-group" id={personaWrapId}>
            <PersonaControls
              key={sessionId ?? "ungrouped"}
              sessionId={sessionId}
              sessionMode={session ? session.persona_mode : null}
              sessionPersonaId={session?.persona_id ?? null}
              onSessionsChanged={refetchSessions}
            />
            <HelpHint area="chat" setting="persona" describes={personaWrapId} />
          </span>
          <span className="chat__head-group">
            <select
              id={modelPickId}
              className="chat__model"
              value={modelId}
              onChange={(e) => setModelId(e.target.value)}
              aria-label="Which model answers"
            >
              <option value="auto">Auto (most-recently-used)</option>
              {chatModels.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name}
                </option>
              ))}
            </select>
            <HelpHint area="chat" setting="model" describes={modelPickId} />
          </span>
          {chatModels.length >= 2 && (
            <span className="chat__head-group">
              <button
                id={compareId}
                type="button"
                className="btn btn--sm"
                onClick={() => setCompareOpen(true)}
              >
                Compare models
              </button>
              <HelpHint area="chat" setting="compare" describes={compareId} />
            </span>
          )}
        </div>
        <CompareModels open={compareOpen} onClose={() => setCompareOpen(false)} chatModels={chatModels} />
        <DocumentsBar sessionId={sessionId} />
        <div className="chat__log" ref={logRef}>
          {turns.length === 0 && (
            <div className="chat__empty">
              <p>Ask anything. A chat model is picked automatically.</p>
              <p className="muted">
                Try <code>/image a bay at dawn</code> or <code>/video a paper boat in the rain</code>{" "}
                to generate media without leaving the conversation.
              </p>
              {!llamaReady && (
                <p className="muted">llama.cpp is not set up yet — open Diagnostics to install it.</p>
              )}
              {llamaReady && models && !hasChatModel && (
                <p className="muted">
                  No model has the “chat” role — import a .gguf on the Models tab.
                </p>
              )}
            </div>
          )}
          {turns.map((t) => (
            <ChatTurn
              key={t.jobId}
              turn={t}
              port={port}
              onCancel={() => void cancelJob(t.jobId)}
              onDelete={() => void remove(t.jobId)}
            />
          ))}
        </div>

        <form
          className="chat__composer"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <textarea
            id={composerId}
            aria-label="Message"
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            onKeyDown={onKeyDown}
            rows={2}
            spellCheck
            placeholder={
              isAnswering
                ? "Waiting for the answer…"
                : "Message, or /image · /video · /edit a prompt — Enter to send, Shift+Enter for a newline"
            }
          />
          <HelpHint area="chat" setting="composer" describes={composerId} />
          <button type="submit" className="btn btn--primary" disabled={!prompt.trim() || isAnswering}>
            {isAnswering ? "…" : "Send"}
          </button>
        </form>
        {error && (
          <p className="error-text" role="alert">
            {error}
          </p>
        )}
      </div>
    </div>
  );
}
