import { useId } from "react";
import { HelpHint } from "../../components/HelpHint";
import { useAdultAllowed, useCivitaiStatus, useLocalApiStatus, useRegistryStatus } from "../../lib/hooks";
import {
  setCivitaiToken,
  setHfToken,
  setLocalApiToken,
  type CivitaiFrontDoor,
} from "../../lib/ipc";
import type { SectionProps } from "./settings-form";
import { TokenActions } from "./TokenActions";
import { useTokenForm } from "./use-token-form";

/** The services AIWM talks to, and the address other tools can reach it at. */
export function NetworkSection({ form, patch }: SectionProps) {
  const offlineId = useId();
  return (
    <>
      <HuggingFaceCard />
      <CivitaiCard
        frontDoor={form.civitai.front_door}
        onFrontDoor={(front_door) => patch({ civitai: { front_door } })}
      />
      <LocalApiCard />
      <section className="card set-group">
        <header className="card__head">
          <h2>Network</h2>
          <span className="card__sub">applies instantly</span>
        </header>
        <div className="set-toggle">
          <input
            id={offlineId}
            type="checkbox"
            checked={form.offline_mode}
            onChange={(e) => patch({ offline_mode: e.target.checked })}
          />
          <label htmlFor={offlineId}>
            <strong>Offline mode</strong> — block every outbound network call
            (model downloads, runtime installs).
          </label>
          <HelpHint area="settings" setting="offline-mode" describes={offlineId} />
        </div>
      </section>
    </>
  );
}

/** Optional Hugging Face token — for gated repos and higher rate limits. Never
 *  required, stored machine-local (not in a backup), applied on restart. */
function HuggingFaceCard() {
  const { data: status } = useRegistryStatus();
  const token = useTokenForm(setHfToken, {
    saved: "Token saved — restart the app to use it.",
    cleared: "Token cleared — restart to apply.",
  });
  const tokenId = useId();

  return (
    <section className="card set-group">
      <header className="card__head">
        <h2>Hugging Face</h2>
        <span className="card__sub">restart to apply</span>
      </header>
      <div className="field">
        <span>
          <label htmlFor={tokenId}>
            Access token — optional, only for <strong>gated</strong> repos or if you
            hit the anonymous rate limit. Stored on this machine only (never in a
            backup). Currently: <strong>{status?.token_set ? "set" : "not set"}</strong>.
          </label>
          <HelpHint area="settings" setting="hf-token" describes={tokenId} />
        </span>
        <input
          id={tokenId}
          type="password"
          value={token.value}
          placeholder={status?.token_set ? "•••••••• (leave blank to keep)" : "hf_…"}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => token.change(e.target.value)}
        />
      </div>
      <TokenActions token={token} isSet={status?.token_set ?? false} />
    </section>
  );
}

/** Optional Civitai API key — for gated/early-access content and higher rate
 *  limits; anonymous browsing works without one. Same machine-local,
 *  never-in-a-backup, restart-to-apply treatment as [`HuggingFaceCard`]. */
function CivitaiCard({
  frontDoor,
  onFrontDoor,
}: {
  frontDoor: CivitaiFrontDoor;
  onFrontDoor: (door: CivitaiFrontDoor) => void;
}) {
  const { data: status } = useCivitaiStatus();
  const token = useTokenForm(setCivitaiToken, {
    saved: "Token saved — restart the app to use it.",
    cleared: "Token cleared — restart to apply.",
  });
  const keyId = useId();
  const doorId = useId();
  const isAdultAllowed = useAdultAllowed();

  return (
    <section className="card set-group">
      <header className="card__head">
        <h2>Civitai</h2>
        <span className="card__sub">restart to apply</span>
      </header>
      {isAdultAllowed && (
        <div className="field">
          <span>
            <label htmlFor={doorId}>Front door — which Civitai catalogue Discover searches</label>
            <HelpHint area="settings" setting="civitai-front-door" describes={doorId} />
          </span>
          <select
            id={doorId}
            value={frontDoor}
            onChange={(e) => onFrontDoor(e.target.value as CivitaiFrontDoor)}
          >
            <option value="com">civitai.com — safe-for-work catalogue</option>
            <option value="red">civitai.red — the whole catalogue, adult models included</option>
          </select>
          <p className="muted">
            Both doors answer the same API, so this picks which host the search and the download
            links go to. Adult models only ever show up when you tick “Show NSFW” in Discover.
          </p>
        </div>
      )}
      <div className="field">
        <span>
          <label htmlFor={keyId}>
            API key — optional, only for <strong>gated/early-access</strong> content or if you
            hit the anonymous rate limit. Stored on this machine only (never in a backup).
            Currently: <strong>{status?.token_set ? "set" : "not set"}</strong>.
          </label>
          <HelpHint area="settings" setting="civitai-key" describes={keyId} />
        </span>
        <input
          id={keyId}
          type="password"
          value={token.value}
          placeholder={status?.token_set ? "•••••••• (leave blank to keep)" : "civitai key…"}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => token.change(e.target.value)}
        />
      </div>
      <TokenActions token={token} isSet={status?.token_set ?? false} />
    </section>
  );
}

/** The unified local API endpoint — one OpenAI-compatible address (`/v1/...`)
 *  that always forwards to whichever model is currently resident on
 *  llama.cpp, so an external tool (continue.dev, aider, …) can point at one
 *  stable address instead of tracking per-runtime ports. Gated by a bearer
 *  token; unlike the Hugging Face token this applies immediately, no restart
 *  needed, since the proxy re-reads the token file on every request. */
function LocalApiCard() {
  const { data: status } = useLocalApiStatus();
  const token = useTokenForm(setLocalApiToken, {
    saved: "Token saved.",
    cleared: "Token cleared — the endpoint now refuses requests.",
  });
  const ids = useId();
  const endpointId = `${ids}-endpoint`;
  const tokenId = `${ids}-token`;

  return (
    <section className="card set-group">
      <header className="card__head">
        <h2>Local API</h2>
        <span className="card__sub">applies immediately</span>
      </header>
      <div className="field">
        <span>
          <label htmlFor={endpointId}>
            Endpoint — point an OpenAI-compatible tool here with{" "}
            <code>Authorization: Bearer &lt;token&gt;</code>. It forwards to whichever
            model is currently loaded on llama.cpp; nothing loaded means a 503.
          </label>
          <HelpHint area="settings" setting="local-api" describes={endpointId} />
        </span>
        <input
          id={endpointId}
          type="text"
          value={status?.endpoint ?? ""}
          readOnly
          spellCheck={false}
        />
      </div>
      <div className="field">
        <span>
          <label htmlFor={tokenId}>
            Bearer token — required; the endpoint refuses every request until one is
            set. Stored on this machine only (never in a backup). Currently:{" "}
            <strong>{status?.token_set ? "set" : "not set"}</strong>.
          </label>
        </span>
        <input
          id={tokenId}
          type="password"
          value={token.value}
          placeholder={status?.token_set ? "•••••••• (leave blank to keep)" : "sk-…"}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => token.change(e.target.value)}
        />
      </div>
      <TokenActions token={token} isSet={status?.token_set ?? false} />
    </section>
  );
}
