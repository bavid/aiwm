# Two editions: NSFW and Business

Both come from the same source. The edition is chosen when the program is
built and cannot be changed afterwards, not by a setting, a config file or a
request.

| | NSFW | Business |
|---|---|---|
| Civitai | civitai.red (default) or civitai.com | civitai.com only |
| "Show NSFW" in Discover | there, off until ticked, then remembered | not there |
| Models marked as adult or uncensored | shown as such | not found, not opened, not suggested |
| Sample pictures rated above "safe" | shown with "Show NSFW" | dropped by the core |
| Downloads from civitai.red | yes | refused, also through a redirect or left over in the queue |
| A pasted download link | loaded | Hugging Face: looked up first, refused if marked; direct Civitai links and other sites: refused |

Diagnostics shows which edition is running.

The Business edition goes by what a model's publisher and Civitai or Hugging
Face say about it: the NSFW flag, tags and the name. A model nobody marked is
not recognised. It does not look at models you import from a file, at prompts,
or at what a model produces.

## Building

Windows app, from the repository root:

```powershell
.\ui\node_modules\.bin\tauri.cmd build
.\ui\node_modules\.bin\tauri.cmd build --features business --config src-tauri/tauri.business.conf.json
```

The two have different names and identifiers, so both can be installed side by
side.

Docker: put `AIWM_EDITION=business` into `.env`, then
`docker compose up -d --build`. Without the line it is the NSFW edition.

From source: `cargo run -p aiwm-core --features business --bin aiwm-cored`.
