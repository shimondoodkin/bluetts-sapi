//! Cuts a program's text into the sentences that are spoken, keeping where
//! each word came from (SAPI counts in UTF-16 units).

use crate::align::Spoken;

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

/// Longest sentence spoken in one go, in characters. A longer one is cut, so
/// that it starts soon and can be cancelled.
const LONGEST: usize = 300;

/// How long a word takes to say, roughly: a unit per letter. Hebrew points
/// are not letters, and a digit is read as a word of its own.
fn weight(word: &str) -> u32 {
    word.chars()
        .filter(|c| c.is_alphanumeric() && !matches!(c, '\u{0591}'..='\u{05C7}'))
        .map(|c| if c.is_numeric() { 4 } else { 1 })
        .sum::<u32>()
        .max(1)
}

/// Every word of the text with the byte it starts at, in order.
fn words(text: &str, src_offset: u32) -> Vec<(usize, Word)> {
    let utf16 = |s: &str| s.encode_utf16().count() as u32;
    let mut out = Vec::new();
    // UTF-16 units before byte `counted`, carried along: recounting from the
    // start for each word would make a long document take minutes.
    let (mut counted, mut units) = (0, src_offset);
    for token in text.split_whitespace() {
        let core = token.trim_matches(|c| !in_word(c));
        if core.is_empty() {
            continue;
        }
        let byte = core.as_ptr() as usize - text.as_ptr() as usize;
        units += utf16(&text[counted..byte]);
        counted = byte;
        let word = Word {
            src_offset: units,
            len: utf16(core),
            weight: weight(core),
        };
        out.push((byte, word));
    }
    out
}

fn words_in(words: &[(usize, Word)], from: usize, to: usize) -> &[(usize, Word)] {
    let first = words.partition_point(|w| w.0 < from);
    &words[first..first + words[first..].partition_point(|w| w.0 < to)]
}

/// Where to end the first part of a range that is too long: after the last
/// clause mark that fits, else at the last space, else mid word.
fn cut(text: &str, from: usize, to: usize) -> Option<usize> {
    let limit = from + text[from..to].char_indices().nth(LONGEST)?.0;
    let head = &text[from..limit];
    let clause = head
        .char_indices()
        .zip(head.chars().skip(1))
        .filter(|((_, c), next)| matches!(c, ',' | ':' | '–' | '—') && next.is_whitespace())
        .last()
        .map(|((i, c), _)| i + c.len_utf8());
    let space = head.rfind(char::is_whitespace);
    Some(clause.or(space).filter(|&i| i > 0).map_or(limit, |i| from + i))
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
    let words = words(text, src_offset);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut pending: Option<usize> = None;
    let mut end = 0;
    for (from, to) in segments(text) {
        let start = *pending.get_or_insert(from);
        end = to;
        if words_in(&words, start, to).len() >= 3 {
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
    let mut out = Vec::new();
    for (mut from, to) in ranges {
        while from < to {
            let at = cut(text, from, to).unwrap_or(to);
            let part = text[from..at].trim();
            if part.contains(|c: char| c.is_alphanumeric()) {
                out.push(Sentence {
                    text: part.to_string(),
                    words: words_in(&words, from, at).iter().map(|w| w.1).collect(),
                    lang: language(part, lang_id, latin_lang),
                });
            }
            from = at;
        }
    }
    out
}

/// The sample each written word starts at. `spoken` is what the model said,
/// which can be more words than were written ("40" is said as two); without
/// it the audio is shared by word length.
pub fn word_starts(words: &[Word], spoken: &[Spoken], total_samples: usize) -> Vec<usize> {
    if spoken.is_empty() || words.is_empty() {
        let sum: u64 = words.iter().map(|w| u64::from(w.weight)).sum();
        return before(words)
            .map(|b| (total_samples as u64 * b / sum.max(1)) as usize)
            .collect();
    }
    match group(words, spoken) {
        Some(firsts) => firsts.iter().map(|&i| spoken[i].start.min(total_samples)).collect(),
        None => spread(words, spoken, total_samples),
    }
}

/// The weight of all the words before each one.
fn before(words: &[Word]) -> impl Iterator<Item = u64> + '_ {
    words.iter().scan(0, |sum, w| {
        let before = *sum;
        *sum += u64::from(w.weight);
        Some(before)
    })
}

/// Gives each written word a run of one or more spoken words, as close to its
/// length as can be, and returns the first of each run. None when fewer words
/// were said than written.
fn group(words: &[Word], spoken: &[Spoken]) -> Option<Vec<usize>> {
    let (n, m) = (words.len(), spoken.len());
    if m < n {
        return None;
    }
    let extra = m - n;
    let letters: u32 = spoken.iter().map(|s| s.letters).sum();
    let weights: u32 = words.iter().map(|w| w.weight).sum();
    let scale = f64::from(letters) / f64::from(weights.max(1));
    let mut ends = vec![0u32; m + 1];
    for (i, s) in spoken.iter().enumerate() {
        ends[i + 1] = ends[i] + s.letters;
    }
    // cost[e]: words 0..=w said by the spoken words before w + e + 1.
    let mut cost = vec![0f64; extra + 1];
    let mut from = vec![0usize; n * (extra + 1)];
    for (w, word) in words.iter().enumerate() {
        let wanted = f64::from(word.weight) * scale;
        let mut next = vec![f64::INFINITY; extra + 1];
        for e in 0..=extra {
            // The words before this one used `w + p` spoken words.
            for p in 0..=e {
                if w == 0 && p > 0 {
                    break;
                }
                let run = f64::from(ends[w + e + 1] - ends[w + p]);
                let total = if w == 0 { 0.0 } else { cost[p] } + (run - wanted).abs();
                if total < next[e] {
                    next[e] = total;
                    from[w * (extra + 1) + e] = p;
                }
            }
        }
        cost = next;
    }
    let mut firsts = vec![0; n];
    let mut e = extra;
    for w in (0..n).rev() {
        let p = from[w * (extra + 1) + e];
        firsts[w] = w + p;
        e = p;
    }
    Some(firsts)
}

/// Words run together when said: place each by its share of the text along the
/// spoken words' timeline.
fn spread(words: &[Word], spoken: &[Spoken], total_samples: usize) -> Vec<usize> {
    let letters: f64 = spoken.iter().map(|s| f64::from(s.letters)).sum();
    let weights: f64 = words.iter().map(|w| f64::from(w.weight)).sum();
    let mut points = Vec::with_capacity(spoken.len() + 1);
    let mut sum = 0.0;
    for s in spoken {
        points.push((sum / letters, s.start as f64));
        sum += f64::from(s.letters);
    }
    points.push((1.0, total_samples as f64));
    before(words)
        .map(|b| {
            let at = b as f64 / weights;
            let i = points.partition_point(|p| p.0 <= at).clamp(1, points.len() - 1);
            let ((a, from), (b, to)) = (points[i - 1], points[i]);
            (from + (to - from) * (at - a) / (b - a)) as usize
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
    use crate::align::Spoken;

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
    fn a_very_long_sentence_is_cut() {
        for text in ["word, ".repeat(300), "word ".repeat(300)] {
            let s = split(&text);
            assert!(s.iter().all(|s| s.text.chars().count() <= 300), "too long");
            let words: Vec<_> = s.iter().flat_map(|s| &s.words).collect();
            assert_eq!(words.len(), 300);
            let units: Vec<u16> = text.encode_utf16().collect();
            for w in words {
                let at = w.src_offset as usize;
                assert_eq!(String::from_utf16_lossy(&units[at..at + w.len as usize]), "word");
            }
        }
        // With nowhere to cut, it is still cut.
        assert!(split(&"a".repeat(1000)).iter().all(|s| s.text.len() <= 300));
    }

    #[test]
    fn a_whole_document_is_planned_quickly() {
        for document in ["This is a line.\n".repeat(25_000), "...\n".repeat(100_000)] {
            let started = std::time::Instant::now();
            split(&document);
            assert!(started.elapsed().as_secs() < 3, "{:?}", started.elapsed());
        }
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
    fn without_timings_word_starts_are_proportional() {
        assert_eq!(word_starts(&[word(1), word(3)], &[], 400), [0, 100]);
        assert!(word_starts(&[], &[], 400).is_empty());
    }

    fn word(weight: u32) -> Word {
        Word { src_offset: 0, len: 1, weight }
    }

    fn spoken(words: &[(usize, u32)]) -> Vec<Spoken> {
        words.iter().map(|&(start, letters)| Spoken { start, letters }).collect()
    }

    #[test]
    fn each_word_starts_when_it_is_spoken() {
        let said = spoken(&[(10, 3), (200, 4), (300, 5)]);
        assert_eq!(word_starts(&[word(3), word(4), word(5)], &said, 900), [10, 200, 300]);
    }

    #[test]
    fn a_number_said_as_several_words_keeps_the_others_in_place() {
        // "page 40 now": the number is said as two words.
        let words = split("page 40 now").remove(0).words;
        let said = spoken(&[(0, 5), (100, 8), (250, 5), (400, 4)]);
        assert_eq!(word_starts(&words, &said, 500), [0, 100, 400]);
    }

    #[test]
    fn words_said_as_one_still_move_forward() {
        let said = spoken(&[(0, 6), (300, 4)]);
        let starts = word_starts(&[word(3), word(3), word(4)], &said, 500);
        assert_eq!((starts[0], starts[2]), (0, 300));
        assert!(starts[1] > 0 && starts[1] < 300, "{starts:?}");
    }

    #[test]
    fn hebrew_vowel_points_do_not_make_a_word_longer() {
        let pointed = split("שָׁלוֹם עוֹלָם טוֹב").remove(0).words;
        let plain = split("שלום עולם טוב").remove(0).words;
        let weights = |w: &[Word]| w.iter().map(|w| w.weight).collect::<Vec<_>>();
        // The vowel letter vav stays; the points go.
        assert_eq!(weights(&pointed), weights(&split("שלום עולם טוב").remove(0).words));
        assert_eq!(weights(&plain), [4, 4, 3]);
    }
    #[test]
    fn rate() {
        assert_eq!(speed(1.0, 10), 3.0);
        assert_eq!(speed(1.0, 0), 1.0);
        assert!((speed(1.0, -99) - 1.0 / 3.0).abs() < 1e-9);
    }
}
