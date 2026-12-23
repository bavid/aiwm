//! Turns search hits into suggestions that are known to fit: reads each
//! repo's file list, a few at a time, and keeps those with a usable file.

use std::collections::HashSet;

use futures_util::{stream, StreamExt};

use super::pick::{self, SuggestedFile, Want};
use crate::registry::{Freshness, Registry, RemoteModel};

/// Repos whose file list is read at most (two small requests each).
const CHECK_LIMIT: usize = 36;
const PARALLEL: usize = 6;

/// A search hit with the file that fits.
#[derive(Debug, Clone)]
pub(crate) struct Fitting {
    pub model: RemoteModel,
    pub file: SuggestedFile,
}

/// What [`fitting`] found.
#[derive(Debug)]
pub(crate) struct Checked {
    pub found: Vec<Fitting>,
    /// Looked at, and nothing in it runs on this card.
    pub unfit: usize,
    /// The file list could not be read.
    pub unreadable: usize,
    pub freshness: Freshness,
}

impl Checked {
    /// Why nothing was found although there was something to look at.
    pub fn nothing_found(&self) -> String {
        if self.unreadable > self.unfit {
            return "Hugging Face found models but did not answer with their files — try \
                    again in a minute."
                .to_string();
        }
        format!(
            "Looked at {} models and nothing in them runs on your card — try another word \
             or another kind of model.",
            self.unfit
        )
    }

    /// Added to a list that is shorter than it could be; empty when all
    /// file lists were read.
    pub fn unread_hint(&self) -> String {
        match self.unreadable {
            0 => String::new(),
            1 => " 1 more model could not be checked just now.".to_string(),
            n => format!(" {n} more models could not be checked just now."),
        }
    }
}

/// Goes through `pool` in order until `want_count` repos with a fitting file
/// are found. A re-upload of a file already in the list is skipped.
pub(crate) async fn fitting(
    registry: &Registry,
    pool: Vec<RemoteModel>,
    want: Want,
    budget_mb: u64,
    want_count: usize,
) -> Checked {
    let mut answers = stream::iter(pool.into_iter().take(CHECK_LIMIT))
        .map(|m| async move {
            let details = registry.details(&m.id).await;
            (m, details)
        })
        .buffered(PARALLEL);

    let mut out = Checked {
        found: Vec::new(),
        unfit: 0,
        unreadable: 0,
        freshness: Freshness::Live,
    };
    let mut seen: HashSet<String> = HashSet::new();
    while out.found.len() < want_count {
        let Some((model, details)) = answers.next().await else {
            break;
        };
        match details {
            Ok(d) => {
                out.freshness = out.freshness.stalest(d.freshness);
                match pick::best_file(&d.data, want, budget_mb) {
                    Some(file) if !seen.insert(content_key(&file)) => {}
                    Some(file) => out.found.push(Fitting { model, file }),
                    None => out.unfit += 1,
                }
            }
            Err(e) => {
                tracing::warn!(model = %model.id, error = %e, "suggestion: file list unreadable");
                out.unreadable += 1;
            }
        }
    }
    out
}

/// The same bytes under another repo name are the same model.
fn content_key(file: &SuggestedFile) -> String {
    file.sha256
        .clone()
        .unwrap_or_else(|| format!("{}:{}", file.path, file.size_bytes))
}
