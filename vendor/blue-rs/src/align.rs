//! The step model's attention from audio frames to text symbols, taken as
//! extra outputs of the graph.

use std::{ops::Range, path::Path};

use anyhow::Result;
use ort::session::{Session, SessionOutputs};

/// The heads that walk through the text in order, as (layer block, head).
const HEADS: [(usize, usize); 3] = [(3, 4), (9, 3), (9, 6)];
/// The attention is (heads, 2, frames, symbols); 1 is the branch that saw the
/// text, the other is the unguided one.
const WITH_TEXT: usize = 1;

/// What the heads saw on the last step, averaged.
#[derive(Clone, Debug)]
pub struct Alignment {
    pub frames: usize,
    pub symbols: usize,
    /// `frames` rows of `symbols` weights.
    pub weights: Vec<f32>,
    /// The symbols of each spoken word.
    pub words: Vec<Range<usize>>,
}

fn output(block: usize) -> String {
    format!("/vf/main_blocks.{block}/attn/Softmax_output_0")
}

/// A protobuf length-delimited field.
fn field(number: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for mut value in [number << 3 | 2, payload.len() as u64] {
        while value > 0x7f {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }
    out.extend_from_slice(payload);
    out
}

/// The step model with the attention layers among its outputs, or as it is
/// when it has none. Protobuf merges a repeated `graph` field (7) into the
/// first, so more outputs (12, each a name) are simply appended to the file.
pub(crate) fn load(path: &Path, provider: crate::Provider) -> Result<Session> {
    let with_outputs = || -> Result<Session> {
        let mut model = std::fs::read(path)?;
        let outputs: Vec<u8> = [3, 9]
            .into_iter()
            .flat_map(|block| field(12, &field(1, output(block).as_bytes())))
            .collect();
        model.extend(field(7, &outputs));
        crate::session_builder_on(provider)?
            .commit_from_memory(&model)
            .map_err(|e| anyhow::anyhow!("{e}"))
    };
    with_outputs().or_else(|e| {
        eprintln!("BlueV3 vector estimator: no word timings from this graph: {e:#}");
        crate::load_session_on(path, provider)
    })
}

/// The average of the chosen heads, if the run returned them.
pub(crate) fn read(out: &SessionOutputs<'_>, words: &[Range<usize>]) -> Option<Alignment> {
    let mut alignment: Option<Alignment> = None;
    for (block, head) in HEADS {
        let (shape, data) = out.get(output(block).as_str())?.try_extract_tensor::<f32>().ok()?;
        let [heads, 2, frames, symbols] = shape.iter().map(|&d| d as usize).collect::<Vec<_>>()[..]
        else {
            return None;
        };
        if head >= heads {
            return None;
        }
        let from = (head * 2 + WITH_TEXT) * frames * symbols;
        let seen = &data[from..from + frames * symbols];
        let sum = alignment.get_or_insert_with(|| Alignment {
            frames,
            symbols,
            weights: vec![0.0; frames * symbols],
            words: words.to_vec(),
        });
        if sum.weights.len() != seen.len() {
            return None;
        }
        for (into, weight) in sum.weights.iter_mut().zip(seen) {
            *into += weight / HEADS.len() as f32;
        }
    }
    alignment
}
