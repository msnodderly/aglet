use std::collections::HashSet;

/// An item's text split into the normalized words that terms are compared
/// with. Built once per item, since each category compares against it.
#[derive(Debug, Clone)]
pub struct MatchText {
    tokens: Vec<String>,
}

impl MatchText {
    pub fn new(text: &str) -> Self {
        Self {
            tokens: tokenize_and_normalize(text),
        }
    }
}

/// Classifier interface for category matching.
pub trait Classifier: Send + Sync {
    fn classify(
        &self,
        text: &MatchText,
        category_name: &str,
        match_category_name: bool,
        also_match: &[String],
    ) -> Option<ImplicitMatch>;
}

/// Which term an implicit match hit: the same type the stored
/// `AssignmentExplanation::ImplicitMatch` records.
pub use crate::model::TextMatchSource as ImplicitMatchSource;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplicitMatch {
    pub matched_term: String,
    pub source: ImplicitMatchSource,
}

/// Boundary-preserving token/phrase matcher with conservative suffix
/// normalization for common English inflections.
#[derive(Debug, Default, Clone, Copy)]
pub struct SubstringClassifier;

impl Classifier for SubstringClassifier {
    fn classify(
        &self,
        text: &MatchText,
        category_name: &str,
        match_category_name: bool,
        also_match: &[String],
    ) -> Option<ImplicitMatch> {
        if text.tokens.is_empty() {
            return None;
        }

        let name_candidates = match_category_name
            .then_some((category_name, ImplicitMatchSource::CategoryName))
            .into_iter();
        let alias_candidates = also_match
            .iter()
            .map(|term| (term.as_str(), ImplicitMatchSource::AlsoMatch));
        for (candidate, source) in name_candidates.chain(alias_candidates) {
            let term = candidate.trim();
            if term.is_empty() {
                continue;
            }
            let needle_tokens = tokenize_and_normalize(term);
            if needle_tokens.is_empty() {
                continue;
            }
            if contains_normalized_phrase(&text.tokens, &needle_tokens) {
                return Some(ImplicitMatch {
                    matched_term: term.to_string(),
                    source,
                });
            }
        }

        None
    }
}

fn contains_normalized_phrase(haystack: &[String], needle: &[String]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn tokenize_and_normalize(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let is_word = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_alphanumeric);
    let mut tokens = Vec::new();
    let mut index = 0usize;

    while index < bytes.len() {
        if !is_word(index) {
            index += 1;
            continue;
        }

        let start = index;
        while is_word(index) {
            index += 1;
        }
        tokens.push(normalize_token(&text[start..index]));

        // A possessive `'s` ends the word: "Sarah's" is the token "sarah".
        if bytes.get(index) == Some(&b'\'')
            && matches!(bytes.get(index + 1), Some(b's' | b'S'))
            && !is_word(index + 2)
        {
            index += 2;
        }
    }

    tokens
}

/// The stem a word is compared by: a plural ending goes first, then one of
/// "ing", "er", and "ed", so that "Meetings" and "meeting" are the same.
fn normalize_token(token: &str) -> String {
    let lower = token.to_ascii_lowercase();
    if lower.len() < 4 {
        return lower;
    }
    if let Some(stem) = lower
        .strip_suffix("ies")
        .or_else(|| lower.strip_suffix("ied"))
    {
        return format!("{stem}y");
    }
    let word = singular(&lower);
    let stem = ["ing", "er", "ed"]
        .iter()
        .find_map(|suffix| word.strip_suffix(suffix).filter(|stem| stem.len() >= 3));
    match stem {
        Some(stem) => single_final_consonant(stem),
        // "expense" is compared as "expens", which "expenses" gives.
        None => word
            .strip_suffix('e')
            .filter(|stem| ends_in_hiss(stem) && stem.len() >= 3)
            .unwrap_or(word),
    }
    .to_string()
}

/// `word` without a plural "s" or, after a hissing sound, "es".
fn singular(word: &str) -> &str {
    let long_enough = |stem: &&str| stem.len() >= 3;
    if let Some(stem) = word
        .strip_suffix("es")
        .filter(|stem| ends_in_hiss(stem))
        .filter(long_enough)
    {
        return stem;
    }
    // A double s ("class") is not a plural.
    word.strip_suffix('s')
        .filter(|stem| !stem.ends_with('s'))
        .filter(long_enough)
        .unwrap_or(word)
}

fn ends_in_hiss(stem: &str) -> bool {
    ["s", "x", "z", "ch", "sh"]
        .iter()
        .any(|ending| stem.ends_with(ending))
}

/// "plann" (from "planning") as "plan"; "call" and "pass" keep both letters.
fn single_final_consonant(stem: &str) -> &str {
    let bytes = stem.as_bytes();
    match bytes {
        [.., a, b] if a == b && !b"aeioulsz".contains(b) && bytes.len() >= 4 => {
            &stem[..stem.len() - 1]
        }
        _ => stem,
    }
}

/// Extract unique hashtag tokens from text, normalized to lowercase and without `#`.
/// A token is the run of ASCII letters, digits, `-`, and `_` after a `#`.
pub fn extract_hashtag_tokens(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.split('#')
        .skip(1)
        .map(|after_hash| {
            after_hash
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|token| !token.is_empty() && seen.insert(token.clone()))
        .collect()
}

/// Return hashtag tokens that do not match existing category names.
pub fn unknown_hashtag_tokens(text: &str, category_names: &[String]) -> Vec<String> {
    let known_categories: HashSet<String> = category_names
        .iter()
        .map(|name| name.trim().to_ascii_lowercase())
        .collect();

    extract_hashtag_tokens(text)
        .into_iter()
        .filter(|token| !known_categories.contains(token))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        extract_hashtag_tokens, normalize_token, tokenize_and_normalize, unknown_hashtag_tokens,
        Classifier, ImplicitMatchSource, MatchText, SubstringClassifier,
    };

    #[test]
    fn test_basic_match() {
        let classifier = SubstringClassifier;
        let matched = classifier
            .classify(&MatchText::new("Call Sarah tomorrow"), "Sarah", true, &[])
            .expect("should match");
        assert_eq!(matched.matched_term, "Sarah");
        assert_eq!(matched.source, ImplicitMatchSource::CategoryName);
    }

    #[test]
    fn test_case_insensitive_match() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(&MatchText::new("call sarah tomorrow"), "Sarah", true, &[])
            .is_some());
    }

    #[test]
    fn test_no_match() {
        let classifier = SubstringClassifier;
        assert_eq!(
            classifier.classify(&MatchText::new("Call Bob tomorrow"), "Sarah", true, &[]),
            None
        );
    }

    #[test]
    fn test_word_boundary_no_partial_match() {
        let classifier = SubstringClassifier;
        assert_eq!(
            classifier.classify(&MatchText::new("Sarahville"), "Sarah", true, &[]),
            None
        );
        assert_eq!(
            classifier.classify(&MatchText::new("Condone this"), "Done", true, &[]),
            None
        );
    }

    #[test]
    fn test_word_boundary_punctuation() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(&MatchText::new("Get it Done!"), "Done", true, &[])
            .is_some());
    }

    #[test]
    fn test_word_boundary_hashtag_prefix() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(&MatchText::new("#high priority"), "High", true, &[])
            .is_some());
    }

    #[test]
    fn test_word_boundary_start_of_string() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(&MatchText::new("Sarah called"), "Sarah", true, &[])
            .is_some());
    }

    #[test]
    fn test_word_boundary_end_of_string() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(&MatchText::new("Call Sarah"), "Sarah", true, &[])
            .is_some());
    }

    #[test]
    fn test_multi_word_match() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(
                &MatchText::new("discuss Project Alpha today"),
                "Project Alpha",
                true,
                &[]
            )
            .is_some());
    }

    #[test]
    fn test_no_match_unrelated_text() {
        let classifier = SubstringClassifier;
        assert_eq!(
            classifier.classify(&MatchText::new("Buy groceries"), "Sarah", true, &[]),
            None
        );
    }

    #[test]
    fn test_suffix_normalization_matches_inflections() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(&MatchText::new("calling Sarah"), "Call", true, &[])
            .is_some());
        assert!(classifier
            .classify(&MatchText::new("review calls"), "Call", true, &[])
            .is_some());
        assert!(classifier
            .classify(&MatchText::new("assigned caller queue"), "Call", true, &[])
            .is_some());
        assert!(classifier
            .classify(&MatchText::new("designing logo"), "Design", true, &[])
            .is_some());
    }

    #[test]
    fn test_alias_match_returns_alias_source() {
        let classifier = SubstringClassifier;
        let matched = classifier
            .classify(
                &MatchText::new("need to dial Alice tomorrow"),
                "Phone Calls",
                true,
                &["dial".to_string(), "ring".to_string()],
            )
            .expect("alias should match");
        assert_eq!(matched.matched_term, "dial");
        assert_eq!(matched.source, ImplicitMatchSource::AlsoMatch);
    }

    #[test]
    fn test_phrase_alias_requires_contiguous_words() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(
                &MatchText::new("board meetings tomorrow"),
                "Meetings",
                true,
                &["board meeting".to_string()],
            )
            .is_some());
        assert_eq!(
            classifier.classify(
                &MatchText::new("meeting with the board tomorrow"),
                "Committee",
                true,
                &["board meeting".to_string()],
            ),
            None
        );
    }

    #[test]
    fn test_possessive_s_is_ignored_for_phrase_matching() {
        let classifier = SubstringClassifier;
        assert!(classifier
            .classify(
                &MatchText::new("tomorrow's board meeting"),
                "Board Meeting",
                true,
                &[]
            )
            .is_some());
    }

    #[test]
    fn test_can_disable_category_name_matching_while_preserving_aliases() {
        let classifier = SubstringClassifier;
        assert_eq!(
            classifier.classify(&MatchText::new("person"), "Person", false, &[]),
            None
        );

        let matched = classifier
            .classify(
                &MatchText::new("Call Bob tomorrow"),
                "Person",
                false,
                &["bob".to_string(), "sally".to_string()],
            )
            .expect("should match alias without category name");
        assert_eq!(matched.matched_term, "bob");
        assert_eq!(matched.source, ImplicitMatchSource::AlsoMatch);
    }

    #[test]
    fn normalize_token_handles_expected_suffixes() {
        assert_eq!(normalize_token("calls"), "call");
        assert_eq!(normalize_token("calling"), "call");
        assert_eq!(normalize_token("caller"), "call");
        assert_eq!(normalize_token("parties"), "party");
        assert_eq!(normalize_token("dogs"), "dog");
        assert_eq!(normalize_token("class"), "class");
        // Both forms of a word give one stem.
        for (one, other) in [
            ("meeting", "Meetings"),
            ("expense", "Expenses"),
            ("invoice", "Invoices"),
            ("case", "cases"),
            ("box", "boxes"),
            ("class", "classes"),
            ("note", "Notes"),
            ("plan", "Planning"),
            ("order", "orders"),
        ] {
            assert_eq!(normalize_token(one), normalize_token(other), "{one}");
        }
        assert_ne!(normalize_token("not"), normalize_token("Notes"));
    }

    #[test]
    fn tokenize_and_normalize_discards_possessive_s_suffix() {
        assert_eq!(
            tokenize_and_normalize("Sarah's board meeting"),
            vec!["sarah".to_string(), "board".to_string(), "meet".to_string()]
        );
    }

    #[test]
    fn extract_hashtag_tokens_normalizes_and_deduplicates() {
        let tokens = extract_hashtag_tokens("Plan #High #FOLLOW-UP and #high #work_item");
        assert_eq!(tokens, vec!["high", "follow-up", "work_item"]);
    }

    #[test]
    fn extract_hashtag_tokens_ignores_bare_hash() {
        let tokens = extract_hashtag_tokens("foo # bar ## #? #_");
        assert_eq!(tokens, vec!["_"]);
    }

    #[test]
    fn unknown_hashtag_tokens_filters_known_categories() {
        let category_names = vec![
            "High".to_string(),
            "Follow-up".to_string(),
            "Work_Item".to_string(),
        ];
        let unknown = unknown_hashtag_tokens(
            "review #high #FOLLOW-UP #work_item #office",
            &category_names,
        );
        assert_eq!(unknown, vec!["office"]);
    }
}
