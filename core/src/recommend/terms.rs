//! From a described wish to words the Hub can search.
//!
//! The Hub matches the text against repo names, so a sentence finds nothing:
//! "best local coding model" has zero hits, "coding" has thousands (measured
//! 2026-12-23). Filler words go, and [`super::run`] searches the remaining
//! words together and one by one.

use crate::registry::RemoteModel;

/// Words searched one by one at most — each costs two requests.
const MAX_WORDS: usize = 3;

/// Words that describe a wish, not a model (English and German).
const FILLER: &[&str] = &[
    "a",
    "an",
    "the",
    "and",
    "or",
    "for",
    "of",
    "to",
    "in",
    "on",
    "with",
    "that",
    "is",
    "me",
    "my",
    "i",
    "want",
    "need",
    "good",
    "best",
    "great",
    "better",
    "top",
    "new",
    "newest",
    "latest",
    "fast",
    "small",
    "local",
    "locally",
    "offline",
    "free",
    "model",
    "models",
    "llm",
    "ai",
    "gguf",
    "some",
    "any",
    "can",
    "run",
    "runs",
    "gpu",
    "vram",
    "image",
    "images",
    "video",
    "videos",
    "picture",
    "pictures",
    "generation",
    "generator",
    "lora",
    "loras",
    "der",
    "die",
    "das",
    "ein",
    "eine",
    "einen",
    "und",
    "oder",
    "für",
    "fuer",
    "mit",
    "zum",
    "zur",
    "ich",
    "will",
    "brauche",
    "gut",
    "gute",
    "guter",
    "gutes",
    "beste",
    "bestes",
    "bester",
    "neu",
    "neue",
    "neues",
    "schnell",
    "schnelle",
    "lokal",
    "lokale",
    "lokales",
    "modell",
    "modelle",
    "ki",
    "bild",
    "bilder",
];

/// The words worth searching, in order, without repeats.
pub(crate) fn search_words(query: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for raw in query.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '!' | '?')) {
        let word = raw
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        if word.is_empty() || FILLER.contains(&word.as_str()) || words.contains(&word) {
            continue;
        }
        words.push(word);
    }
    words
}

/// The words searched on their own next to the whole phrase.
pub(crate) fn single_words(words: &[String]) -> &[String] {
    if words.len() < 2 {
        return &[];
    }
    &words[..words.len().min(MAX_WORDS)]
}

/// How many of `words` a repo names in its id or tags.
pub(crate) fn matches(words: &[String], m: &RemoteModel) -> usize {
    let id = m.id.to_lowercase();
    words
        .iter()
        .filter(|w| {
            id.contains(w.as_str()) || m.tags.iter().any(|t| t.to_lowercase().contains(w.as_str()))
        })
        .count()
}

/// Words that mark sexual content, in a repo's name and tags or in the wish.
const ADULT: &[&str] = &["nsfw", "porn", "hentai", "sex", "nude", "xxx", "erotic"];

/// Sexual models only show up for someone who asked for them.
pub(crate) fn is_unasked_adult(words: &[String], m: &RemoteModel) -> bool {
    let names_it = |s: &str| {
        let s = s.to_lowercase();
        ADULT.iter().any(|a| s.contains(a))
    };
    let is_asked = words.iter().any(|w| names_it(w) || w == "uncensored");
    !is_asked
        && (names_it(&m.id)
            || m.tags
                .iter()
                .any(|t| t == "not-for-all-audiences" || names_it(t)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_is_reduced_to_what_names_a_model() {
        assert_eq!(search_words("best local coding model"), ["coding"]);
        assert_eq!(
            search_words("Ich brauche ein gutes Modell für Deutsch, deutsch!"),
            ["deutsch"]
        );
        assert_eq!(search_words("qwen2.5 coder"), ["qwen2.5", "coder"]);
        assert!(search_words("the best model").is_empty());
    }

    #[test]
    fn one_word_needs_no_second_search() {
        let one = search_words("anime");
        assert!(single_words(&one).is_empty());
        let many = search_words("a b2 c3 d4 e5");
        assert_eq!(single_words(&many).len(), MAX_WORDS);
    }
}
