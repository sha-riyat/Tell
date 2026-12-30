use crate::context::window_probe::AppProfile;
use std::collections::BTreeMap;

pub struct PostProcessOptions<'a> {
    pub lang_code: &'a str,
    pub profile: AppProfile,
    pub remove_disfluencies: bool,
    pub smart_french_typography: bool,
    pub prepend_space: bool,
    pub snippets: &'a BTreeMap<String, String>,
}

/// Deterministic, zero-RAM text post-processor tailored for French & multilingual dictation.
/// Guarantees zero `U+00A0` / `U+202F` non-breaking spaces in `AppProfile::Code` so compilers
/// and shells never break.
pub fn postprocess_utterance(raw: &str, opts: &PostProcessOptions<'_>) -> (String, usize) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), 0);
    }

    // 1. Always sanitize non-breaking spaces coming from raw model tokens when in Code/Terminal
    let mut text = trimmed.replace(['\u{00A0}', '\u{202F}'], " ");

    // 2. Voice snippet expansion (case-insensitive exact or inline phrase triggers)
    if !opts.snippets.is_empty() {
        let lower_whole = text
            .trim_end_matches(['.', ',', '!', '?'])
            .trim()
            .to_lowercase();
        if let Some(exact_replacement) = opts.snippets.get(&lower_whole) {
            return (exact_replacement.clone(), count_words(exact_replacement));
        }
        for (trigger, replacement) in opts.snippets {
            if !trigger.is_empty() {
                text = replace_case_insensitive_phrase(&text, trigger, replacement);
            }
        }
    }

    // 3. Disfluency & stutter removal ("euh", "hum", immediate duplicate words "je je")
    if opts.remove_disfluencies {
        text = strip_disfluencies_and_stutters(&text, opts.lang_code);
    }

    // 4. Context-aware French punctuation normalization (strictly ASCII spaces!)
    if opts.smart_french_typography && opts.lang_code.eq_ignore_ascii_case("fr") {
        text = normalize_french_punctuation(&text, opts.profile);
    }

    // 5. Ensure clean sentence-start capitalization if previous words were pruned
    text = recase_leading_char(&text);

    // Guarantee invariant: zero U+00A0 / U+202F in Code profile
    if opts.profile == AppProfile::Code {
        text = text.replace(['\u{00A0}', '\u{202F}'], " ");
    }

    let words = count_words(&text);
    if text.is_empty() {
        return (String::new(), 0);
    }

    if opts.prepend_space && !text.starts_with(['\n', '\r']) {
        text.insert(0, ' ');
    }

    (text, words)
}

pub fn count_words(s: &str) -> usize {
    s.split_whitespace()
        .filter(|tok| tok.chars().any(|c| c.is_alphanumeric()))
        .count()
}

fn is_filler(word_clean_lower: &str, lang: &str) -> bool {
    if lang.eq_ignore_ascii_case("fr") {
        matches!(word_clean_lower, "euh" | "euuh" | "hum" | "hmm" | "heu")
    } else if lang.eq_ignore_ascii_case("en") {
        matches!(word_clean_lower, "uh" | "um" | "umm" | "erm" | "hmm")
    } else {
        matches!(word_clean_lower, "uh" | "um" | "euh" | "hmm")
    }
}

fn strip_disfluencies_and_stutters(input: &str, lang: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    let mut prev_norm = String::new();

    for raw_tok in input.split(' ') {
        if raw_tok.is_empty() {
            continue;
        }
        let (lead, core, trail) = split_token_affixes(raw_tok);
        let lower = core.to_lowercase();

        if !lower.is_empty() && is_filler(&lower, lang) {
            // Preserve sentence/clause punctuation attached to a mid-sentence filler ("bonjour euh, on" / "... euh.")
            if trail.contains(['.', '?', '!', ','])
                && let Some(last) = kept.last_mut()
                && !last.ends_with(['.', '?', '!', ','])
            {
                let end_p = trail
                    .chars()
                    .find(|c| matches!(c, '.' | '?' | '!' | ','))
                    .unwrap_or(',');
                last.push(end_p);
            }
            continue;
        }

        // Immediate single-word stutter deduplication (e.g. "on on", "teste teste"),
        // ignoring intentional grammar pairs like "nous nous" / "vous vous" in French!
        let intentional_pair = matches!(lower.as_str(), "nous" | "vous");
        if !lower.is_empty() && !intentional_pair && lower == prev_norm && lead.is_empty() {
            // Transfer trailing punctuation to previous token if present
            if !trail.is_empty()
                && let Some(last) = kept.last_mut()
            {
                last.push_str(trail);
            }
            continue;
        }

        prev_norm = if trail.contains(['.', ',', '?', '!', ';', ':']) {
            String::new()
        } else {
            lower
        };
        kept.push(format!("{lead}{core}{trail}"));
    }

    // Collapse stray ", ," or leading comma left after leading filler removal
    let mut joined = kept.join(" ");
    while joined.starts_with([',', ' ']) {
        joined = joined[1..].trim_start().to_string();
    }
    joined = joined.replace(" ,", ",");
    joined
}

fn split_token_affixes(tok: &str) -> (&str, &str, &str) {
    let start = tok
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(i, _)| i)
        .unwrap_or(tok.len());
    if start == tok.len() {
        return (tok, "", "");
    }
    let end = tok
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(start);
    (&tok[..start], &tok[start..end], &tok[end..])
}

fn normalize_french_punctuation(input: &str, profile: AppProfile) -> String {
    // Remove accidental space before ',' or '.'
    let mut out = input.replace(" ,", ",").replace(" .", ".");
    if profile == AppProfile::Text {
        // In French prose, high punctuation (? ! ; :) takes a single clean space before it.
        // We use standard ASCII ' ' (never U+00A0 by default) so copy-pasting into any app stays clean.
        for mark in ['?', '!', ';', ':'] {
            let tight = format!("{mark}");
            let spaced = format!(" {mark}");
            let double_spaced = format!("  {mark}");
            // Normalize only standalone marks preceded by an alphanumeric char (avoid breaking URLs like https://)
            out = space_french_high_punct(&out, mark);
            while out.contains(&double_spaced) {
                out = out.replace(&double_spaced, &spaced);
            }
            let _ = tight;
        }
    }
    out
}

fn space_french_high_punct(s: &str, mark: char) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut res = String::with_capacity(s.len() + 4);
    for i in 0..chars.len() {
        let c = chars[i];
        if c == mark && i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            // Do not insert space inside "http://", "12:30", or repeated "!!" / "?!"
            let is_colon_compound = mark == ':'
                && (next == Some('/')
                    || (prev.is_ascii_digit() && next.is_some_and(|n| n.is_ascii_digit())));
            if !is_colon_compound && prev.is_alphanumeric() {
                res.push(' ');
            }
        }
        res.push(c);
    }
    res
}

fn recase_leading_char(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    if first.is_lowercase() {
        let mut out = first.to_uppercase().to_string();
        out.push_str(chars.as_str());
        out
    } else {
        s.to_string()
    }
}

fn replace_case_insensitive_phrase(haystack: &str, trigger: &str, replacement: &str) -> String {
    let lower_h = haystack.to_lowercase();
    let lower_t = trigger.to_lowercase();
    if lower_h.len() != haystack.len() || !lower_h.contains(&lower_t) {
        return haystack.to_string();
    }
    let mut result = String::with_capacity(haystack.len());
    let mut cursor = 0;
    while let Some(rel) = lower_h[cursor..].find(&lower_t) {
        let idx = cursor + rel;
        let end = idx + lower_t.len();
        let left_ok = idx == 0
            || !haystack[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric());
        let right_ok = end == haystack.len()
            || !haystack[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric());
        if left_ok && right_ok {
            result.push_str(&haystack[cursor..idx]);
            result.push_str(replacement);
            cursor = end;
        } else {
            result.push_str(&haystack[cursor..end]);
            cursor = end;
        }
    }
    result.push_str(&haystack[cursor..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_french_disfluencies_and_stutters_cleanly() {
        let snippets = BTreeMap::new();
        let opts = PostProcessOptions {
            lang_code: "fr",
            profile: AppProfile::Text,
            remove_disfluencies: true,
            smart_french_typography: true,
            prepend_space: false,
            snippets: &snippets,
        };
        let (out, words) =
            postprocess_utterance("Euh, bonjour euh, on teste teste le moteur!", &opts);
        assert_eq!(out, "Bonjour, on teste le moteur !");
        assert_eq!(words, 5);
    }

    #[test]
    fn preserves_nous_nous_and_never_emits_nbsp_in_code() {
        let snippets = BTreeMap::new();
        let opts = PostProcessOptions {
            lang_code: "fr",
            profile: AppProfile::Code,
            remove_disfluencies: true,
            smart_french_typography: true,
            prepend_space: false,
            snippets: &snippets,
        };
        let (out, _) = postprocess_utterance(
            "nous nous connectons sur\u{00A0}http://localhost:8080?",
            &opts,
        );
        assert!(!out.contains('\u{00A0}'));
        assert!(!out.contains('\u{202F}'));
        assert!(out.contains("Nous nous connectons"));
        assert!(out.contains("http://localhost:8080?"));
    }

    #[test]
    fn expands_exact_voice_snippet() {
        let mut snippets = BTreeMap::new();
        snippets.insert("nouveau paragraphe".to_string(), "\n\n".to_string());
        let opts = PostProcessOptions {
            lang_code: "fr",
            profile: AppProfile::Text,
            remove_disfluencies: true,
            smart_french_typography: true,
            prepend_space: true,
            snippets: &snippets,
        };
        let (out, words) = postprocess_utterance("Nouveau paragraphe.", &opts);
        assert_eq!(out, "\n\n");
        assert_eq!(words, 0);
    }
}
