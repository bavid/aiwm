import type { TokenForm } from "./use-token-form";

/** The buttons and the outcome under a token field. */
export function TokenActions({ token, isSet }: { token: TokenForm; isSet: boolean }) {
  return (
    <div className="set-actions">
      <button
        type="button"
        className="btn"
        disabled={token.isBusy || !token.value.trim()}
        onClick={() => void token.save()}
      >
        {token.isBusy ? "Saving…" : "Save token"}
      </button>
      {isSet && (
        <button
          type="button"
          className="btn"
          disabled={token.isBusy}
          onClick={() => void token.clear()}
        >
          Clear
        </button>
      )}
      {token.message && <span className="muted">{token.message}</span>}
      {token.error && (
        <span className="error-text" role="alert">
          {token.error}
        </span>
      )}
    </div>
  );
}
