//! Cuts a program's text into the sentences that are spoken, keeping where
//! each word came from (SAPI counts in UTF-16 units).

#[derive(Debug, Clone, PartialEq)]
pub struct Sentence {
    pub text: String,
    pub words: Vec<Word>,
    pub lang: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Word {
    pub src_offset: u32,
    pub len: u32,
    pub weight: u32,
}

/// Letters, digits and the marks written on them (niqqud, accents).
fn in_word(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '\u{0300}'..='\u{036F}')
        || (matches!(c, '\u{0591}'..='\u{05C7}') && !matches!(c, '\u{05BE}' | '\u{05C0}' | '\u{05C3}' | '\u{05C6}'))
}

/// Byte ranges ending after a newline, or after sentence punctuation that is
/// followed by space or the end.
fn segments(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut ended = false;
    for (i, c) in text.char_indices() {
        if c == '\n' || (ended && c.is_whitespace()) {
            out.push((start, i));
            start = i;
            ended = false;
        } else if matches!(c, '.' | '!' | '?' | '…' | ';' | '׃') {
            ended = true;
        } else if !matches!(c, '"' | '\'' | ')' | ']' | '”' | '’' | '»') {
            ended = false;
        }
    }
    out.push((start, text.len()));
    out
}

fn words(text: &str, at: usize, end: usize, src_offset: u32) -> Vec<Word> {
    let utf16 = |s: &str| s.encode_utf16().count() as u32;
    let mut out = Vec::new();
    for token in text[at..end].split_whitespace() {
        let core = token.trim_matches(|c| !in_word(c));
        if core.is_empty() {
            continue;
        }
        let byte = core.as_ptr() as usize - text.as_ptr() as usize;
        out.push(Word {
            src_offset: src_offset + utf16(&text[..byte]),
            len: utf16(core),
            weight: core.chars().filter(|c| c.is_alphanumeric()).count().max(1) as u32,
        });
    }
    out
}

fn known(lang: &str) -> Option<&'static str> {
    ["he", "en", "de", "es", "it", "ru"].into_iter().find(|l| *l == lang)
}

/// Script first (Hebrew, Cyrillic), then what the program set, then the voice's
/// language for Latin text.
fn language(text: &str, lang_id: u16, latin_lang: &str) -> &'static str {
    if text.chars().any(|c| matches!(c, '\u{05D0}'..='\u{05EA}')) {
        return "he";
    }
    if text.chars().any(|c| matches!(c, '\u{0400}'..='\u{04FF}')) {
        return "ru";
    }
    let program = match lang_id & 0x3FF {
        0x09 => Some("en"),
        0x07 => Some("de"),
        0x0A => Some("es"),
        0x10 => Some("it"),
        // Hebrew and Russian only decide text with no letters in it.
        0x0D if !text.chars().any(char::is_alphabetic) => Some("he"),
        0x19 if !text.chars().any(char::is_alphabetic) => Some("ru"),
        _ => None,
    };
    program.or_else(|| known(latin_lang)).unwrap_or("en")
}

/// The sentences of one text fragment. A sentence under three words joins the
/// next one, or the previous one when it is last.
pub fn sentences(text: &str, src_offset: u32, lang_id: u16, latin_lang: &str) -> Vec<Sentence> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut pending: Option<usize> = None;
    let mut end = 0;
    for (from, to) in segments(text) {
        let start = *pending.get_or_insert(from);
        end = to;
        if words(text, start, to, src_offset).len() >= 3 {
            ranges.push((start, to));
            pending = None;
        }
    }
    if let Some(start) = pending {
        match ranges.last_mut() {
            Some(last) => last.1 = end,
            None => ranges.push((start, end)),
        }
    }
    ranges
        .into_iter()
        .filter_map(|(from, to)| {
            let words = words(text, from, to, src_offset);
            let text = text[from..to].trim();
            (!words.is_empty()).then(|| Sentence {
                text: text.to_string(),
                words,
                lang: language(text, lang_id, latin_lang),
            })
        })
        .collect()
}

/// The sample each word starts at, sharing the audio by word length.
pub fn word_starts(words: &[Word], total_samples: usize) -> Vec<usize> {
    let sum: u64 = words.iter().map(|w| u64::from(w.weight)).sum();
    let mut before = 0;
    words
        .iter()
        .map(|w| {
            let at = total_samples as u64 * before / sum.max(1);
            before += u64::from(w.weight);
            at as usize
        })
        .collect()
}

/// The model's speed for a voice speed and a SAPI rate of -10 to 10.
pub fn speed(base: f32, sapi_rate: i32) -> f64 {
    f64::from(base) * 3f64.powf(f64::from(sapi_rate.clamp(-10, 10)) / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<Sentence> {
        sentences(text, 0, 0, "en")
    }

    #[test]
    fn splits_on_sentence_end() {
        let s = split("One two three. Four five six!");
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].text, "One two three.");
        assert_eq!(s[1].text, "Four five six!");
    }

    #[test]
    fn newlines_split_too() {
        assert_eq!(split("one two three\nfour five six").len(), 2);
    }

    #[test]
    fn short_fragment_joins_neighbour() {
        for text in ["Yes. I can do that.", "I can do that. Yes."] {
            let s = split(text);
            assert_eq!(s.len(), 1, "{text}");
            assert_eq!(s[0].text, text);
            assert_eq!(s[0].words.len(), 5);
        }
    }

    #[test]
    fn decimal_point_does_not_split() {
        assert_eq!(split("It costs 3.5 dollars today.").len(), 1);
    }

    #[test]
    fn offsets_are_utf16() {
        let s = sentences("😀 hi there friend", 10, 0, "en");
        assert_eq!(s[0].words[0].src_offset, 13);
        assert_eq!(s[0].words[0].len, 2);
        assert_eq!(s[0].words.len(), 3);
    }

    #[test]
    fn punctuation_is_outside_the_word() {
        let s = split("(Hello), dear world.");
        assert_eq!((s[0].words[0].src_offset, s[0].words[0].len), (1, 5));
    }

    #[test]
    fn niqqud_stays_in_word() {
        let text = "שָׁלוֹם לָכֶם חֲבֵרִים";
        let s = split(text);
        let expected: Vec<u32> = text.split(' ').map(|w| w.encode_utf16().count() as u32).collect();
        assert_eq!(s[0].words.iter().map(|w| w.len).collect::<Vec<_>>(), expected);
    }

    #[test]
    fn nothing_to_say() {
        for text in ["", "   ", "... !?", "😀", "\n\n"] {
            assert!(split(text).is_empty(), "{text:?}");
        }
    }

    #[test]
    fn language() {
        let lang = |text, id, latin| sentences(text, 0, id, latin)[0].lang;
        assert_eq!(lang("שלום לכולם", 0x409, "en"), "he");
        assert_eq!(lang("Привет всем", 0, "en"), "ru");
        assert_eq!(lang("Hallo du da", 0x407, "en"), "de");
        assert_eq!(lang("ciao a tutti", 0, "it"), "it");
        assert_eq!(lang("hola a todos", 0x40A, "en"), "es");
        // A program's Hebrew or unknown language says nothing about Latin text.
        assert_eq!(lang("hello there", 0x40D, "en"), "en");
        assert_eq!(lang("hello there", 0x411, "nonsense"), "en");
        // Numbers alone follow the program's language.
        assert_eq!(lang("2026.", 0x40D, "en"), "he");
    }

    #[test]
    fn word_starts_are_proportional() {
        let word = |weight| Word { src_offset: 0, len: 1, weight };
        assert_eq!(word_starts(&[word(1), word(3)], 400), [0, 100]);
        assert!(word_starts(&[], 400).is_empty());
    }

    #[test]
    fn rate() {
        assert_eq!(speed(1.0, 10), 3.0);
        assert_eq!(speed(1.0, 0), 1.0);
        assert!((speed(1.0, -99) - 1.0 / 3.0).abs() < 1e-9);
    }
}
