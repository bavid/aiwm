//! AIWM comes in two editions from the same source: the NSFW edition reaches
//! everything, the Business edition neither finds nor loads adult models.
//!
//! The edition is fixed when the program is built (`--features business`), so
//! no setting, config file or request can turn one into the other. It decides
//! which models can be found and downloaded; it does not judge what a model is
//! asked for or produces.

use serde::{Deserialize, Serialize};

use crate::registry::RemoteModel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edition {
    Business,
    Nsfw,
}

/// Mark sexual content anywhere in a model's name or tags or in a wish.
const ADULT: &[&str] = &["nsfw", "porn", "hentai", "erotic"];
/// The same, but only where a word begins: "unisex" and "Essex" are harmless.
const ADULT_STARTS: &[&str] = &["sex", "nude", "xxx"];
/// Words that mark a model whose safety training was removed.
const UNCENSORED: &[&str] = &["uncensored", "abliterated"];
/// Hugging Face's own tag for adult models.
const HF_ADULT_TAG: &str = "not-for-all-audiences";

fn has_any(text: &str, words: &[&str]) -> bool {
    let text = text.to_lowercase();
    words.iter().any(|w| text.contains(w))
}

/// Whether a wish or a name asks for sexual content.
pub(crate) fn names_adult(text: &str) -> bool {
    has_any(text, ADULT)
        || text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| ADULT_STARTS.iter().any(|w| word.starts_with(w)))
}

/// Where a download link leads, as far as an edition cares.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LinkTarget {
    /// `owner/repo`
    HuggingFace(String),
    Civitai,
    Elsewhere,
}

pub(crate) fn link_target(url: &str) -> LinkTarget {
    let Ok(url) = reqwest::Url::parse(url) else {
        return LinkTarget::Elsewhere;
    };
    match url.host_str() {
        Some("huggingface.co") => {
            let mut parts = url.path_segments().into_iter().flatten();
            match (parts.next(), parts.next()) {
                (Some(owner), Some(repo)) if !repo.is_empty() => {
                    LinkTarget::HuggingFace(format!("{owner}/{repo}"))
                }
                _ => LinkTarget::Elsewhere,
            }
        }
        Some("civitai.com" | "www.civitai.com") => LinkTarget::Civitai,
        _ => LinkTarget::Elsewhere,
    }
}

/// Whether a model is marked as sexual, by its source or by its publisher.
pub(crate) fn is_adult(m: &RemoteModel) -> bool {
    m.nsfw
        || names_adult(&m.id)
        || m.name.as_deref().is_some_and(names_adult)
        || m.tags.iter().any(|t| t == HF_ADULT_TAG || names_adult(t))
}

impl Edition {
    /// The edition this program was built as.
    pub const BUILT: Self = if cfg!(feature = "business") {
        Self::Business
    } else {
        Self::Nsfw
    };

    pub fn allows_adult(self) -> bool {
        self == Self::Nsfw
    }

    /// Whether this edition may show and load `m`.
    pub(crate) fn allows(self, m: &RemoteModel) -> bool {
        let is_allowed = |text: &str| self.allows_name(text);
        self.allows_adult()
            || !is_adult(m)
                && is_allowed(&m.id)
                && m.name.as_deref().is_none_or(is_allowed)
                && m.tags.iter().all(|t| is_allowed(t))
    }

    /// Whether a model may be offered that nothing but its name is known of.
    pub(crate) fn allows_name(self, name: &str) -> bool {
        self.allows_adult() || !(names_adult(name) || has_any(name, UNCENSORED))
    }

    /// Whether this edition may download from `url`: civitai.red is the door to
    /// Civitai's adult catalogue.
    pub(crate) fn allows_url(self, url: &str) -> bool {
        let is_red = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| {
                u.host_str()
                    .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
            })
            .is_some_and(|h| h == "civitai.red" || h.ends_with(".civitai.red"));
        self.allows_adult() || !is_red
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_business_edition_refuses_civitai_red() {
        for url in [
            "https://civitai.red/api/download/models/1",
            "https://CIVITAI.red./x",
            "https://cdn.civitai.red/x",
        ] {
            assert!(Edition::Nsfw.allows_url(url));
        }
        assert!(!Edition::Business.allows_url("https://civitai.red/api/download/models/1"));
        assert!(!Edition::Business.allows_url("https://cdn.CIVITAI.red./x"));
        assert!(Edition::Business.allows_url("https://civitai.com/api/download/models/1"));
        assert!(Edition::Business.allows_url("https://civitai.red.example/x"));
    }

    #[test]
    fn harmless_words_are_not_taken_for_adult_ones() {
        for name in ["Unisex Shirt", "Essex Harbour", "Sussex-LoRA", "Xxl Poster"] {
            assert!(Edition::Business.allows_name(name), "{name}");
        }
        for name in [
            "Hentai Mix XL",
            "my_nsfw",
            "Sexy Pose",
            "nudes",
            "Qwen-abliterated",
        ] {
            assert!(!Edition::Business.allows_name(name), "{name}");
            assert!(Edition::Nsfw.allows_name(name), "{name}");
        }
    }

    #[test]
    fn a_link_says_which_model_it_loads() {
        assert_eq!(
            link_target("https://huggingface.co/Qwen/Qwen3/resolve/main/a.gguf?download=true"),
            LinkTarget::HuggingFace("Qwen/Qwen3".into())
        );
        assert_eq!(
            link_target("https://civitai.com/api/download/models/7"),
            LinkTarget::Civitai
        );
        for url in [
            "https://huggingface.co/",
            "https://short.test/x",
            "nonsense",
        ] {
            assert_eq!(link_target(url), LinkTarget::Elsewhere, "{url}");
        }
    }

    #[test]
    fn the_edition_follows_the_build() {
        assert_eq!(Edition::BUILT.allows_adult(), !cfg!(feature = "business"));
    }
}
