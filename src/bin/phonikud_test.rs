//! Benchmark tool — runs multiple TTS syntheses to measure warmup vs steady-state.

use std::sync::Arc;
use std::time::Instant;

use phonikud_sapi::bridge::PhonikudSynthesizer;
use phonikud_sapi::sapi::TtsSynthesizer;
use phonikud_sapi::tts::TTSConfig;
use std::path::PathBuf;

fn main() {
    env_logger::init();

    let phrases: &[&str] = &[
        // Short
        "שלום",
        "מה שלומך",
        // Medium
        "היום יום יפה מאוד והשמש זורחת בחוץ",
        // Long
        "בוקר טוב לכולם, היום אנחנו הולכים לדבר על הטכנולוגיה החדשה שמשנה את העולם שלנו",
        // Very long
        "החינוך הוא הכלי החשוב ביותר שיש לנו כדי לשנות את העולם. כל ילד וילדה ראויים לקבל חינוך איכותי שיאפשר להם לממש את הפוטנציאל שלהם ולתרום לחברה",
        // Repeat short to show cached performance
        "שלום",
        "מה שלומך",
    ];

    let models_dir = find_models_dir();
    let phonikud_model = models_dir.join("phonikud.onnx");
    let phonikud_tokenizer = models_dir.join("tokenizer.json");

    let tts_config = TTSConfig::new(&models_dir);

    eprintln!("=== Config: device={} ===", tts_config.device);
    let t_load = Instant::now();

    let synth = PhonikudSynthesizer::new(
        tts_config,
        &phonikud_model.to_string_lossy(),
        &phonikud_tokenizer.to_string_lossy(),
    )
    .unwrap_or_else(|e| {
        eprintln!("Error: {e}");
        std::process::exit(1);
    });
    eprintln!("Models loaded in {:.2?}\n", t_load.elapsed());

    let synth: Arc<dyn TtsSynthesizer> = Arc::new(synth);

    for (i, phrase) in phrases.iter().enumerate() {
        eprintln!("=== Run {} — \"{}\" ===", i + 1, phrase);
        let t = Instant::now();

        let output = synth.synthesize(phrase, None, None, false).unwrap_or_else(|e| {
            eprintln!("Error: {e}");
            std::process::exit(1);
        });
        let samples = output.samples;
        let sr = output.sample_rate;

        let duration = samples.len() as f64 / sr as f64;
        let elapsed = t.elapsed();
        eprintln!(
            "  synth: {:.2?}  audio: {:.2}s  RTF: {:.2}x\n",
            elapsed,
            duration,
            elapsed.as_secs_f64() / duration,
        );
    }

    // Test sentence-level streaming with word events
    eprintln!("=== Sentence streaming test ===");
    let long_text = "שלום לכולם. היום אנחנו נדבר על נושא חשוב מאוד. \
                     החינוך הוא הכלי החשוב ביותר שיש לנו. \
                     כל ילד ראוי לחינוך איכותי! מה דעתכם?";
    eprintln!("Text: \"{long_text}\"");
    let t = Instant::now();
    let mut sentence_count = 0usize;
    let mut total_words = 0usize;
    let mut total_samples = 0usize;
    let mut first_sentence_time: Option<std::time::Duration> = None;

    let metadata = synth
        .synthesize_sentences(long_text, None, None, false, &mut |_orig, words, audio| {
            sentence_count += 1;
            total_words += words.len();
            total_samples += audio.len();

            if first_sentence_time.is_none() {
                first_sentence_time = Some(t.elapsed());
            }

            let dur = audio.len() as f64 / 44100.0;
            eprintln!(
                "  sentence {}: {} words, {:.2}s audio",
                sentence_count,
                words.len(),
                dur,
            );
            for w in words {
                eprintln!(
                    "    word {:?} @ {:.3}s-{:.3}s  span={:?}",
                    w.text, w.start_sec, w.end_sec, w.original_span,
                );
            }
            Ok(())
        })
        .unwrap_or_else(|e| {
            eprintln!("Error: {e}");
            std::process::exit(1);
        });

    let elapsed = t.elapsed();
    let total_dur = total_samples as f64 / 44100.0;
    eprintln!();
    eprintln!("  sentences: {sentence_count}");
    eprintln!("  total words: {total_words}");
    eprintln!("  total audio: {:.2}s", total_dur);
    eprintln!("  time to first sentence: {:.2?}", first_sentence_time.unwrap_or_default());
    eprintln!("  total elapsed: {elapsed:.2?}");
    eprintln!("  RTF: {:.2}x", elapsed.as_secs_f64() / total_dur);
    eprintln!("  IPA: \"{}\"", metadata.combined_ipa);
}

fn find_models_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));

    if exe_dir.join("models").exists() {
        return exe_dir.join("models");
    }
    let repo_root = exe_dir.parent().and_then(|p| p.parent());
    match repo_root {
        Some(root) if root.join("models").exists() => root.join("models"),
        _ => {
            eprintln!("Error: Cannot find 'models' directory.");
            std::process::exit(1);
        }
    }
}
