//! Optional local WordPiece encoder for history lookup. No network or chat credentials.
use ort::{session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path, sync::Mutex};

pub struct HistoryEncoder {
    vocab: HashMap<String, i64>,
    session: Mutex<Session>,
    pub revision: String,
    pub dimensions: usize,
}

impl HistoryEncoder {
    pub fn load(directory: &Path, library: &Path) -> Option<Self> {
        Self::load_device(directory, library, None)
    }
    pub fn load_device(directory: &Path, library: &Path, gpu: Option<u16>) -> Option<Self> {
        let model = directory.join("bge.onnx");
        let vocab = std::fs::read_to_string(directory.join("vocab.txt")).ok()?;
        let mut hash = Sha256::new();
        hash.update(vocab.as_bytes());
        std::io::copy(&mut std::fs::File::open(&model).ok()?, &mut hash).ok()?;
        let revision = format!("wordpiece-cls-v1-{:x}", hash.finalize());
        let vocab: HashMap<_, _> = vocab
            .lines()
            .enumerate()
            .map(|(i, w)| (w.to_owned(), i as i64))
            .collect();
        for token in ["[CLS]", "[SEP]", "[UNK]"] {
            vocab.get(token)?;
        }
        if !library.is_absolute() || !library.is_file() {
            return None;
        }
        let trace = if gpu.is_some() {
            Some(tempfile::tempdir().ok()?)
        } else {
            None
        };
        let mut encoder = std::panic::catch_unwind(|| {
            ort::init_from(library.to_str()?).commit().ok()?;
            let mut builder = Session::builder()
                .ok()?
                .with_intra_threads(2)
                .ok()?
                .with_inter_threads(1)
                .ok()?;
            if let Some(id) = gpu {
                use ort::execution_providers::CUDAExecutionProvider;
                let ep = CUDAExecutionProvider::default()
                    .with_device_id(i32::from(id))
                    .build()
                    .error_on_failure();
                builder = builder
                    .with_profiling(trace.as_ref()?.path().join("diagnostic"))
                    .ok()?
                    .with_execution_providers([ep])
                    .ok()?;
            }
            let session = builder.commit_from_file(model).ok()?;
            Some(Self {
                vocab,
                session: Mutex::new(session),
                revision,
                dimensions: 0,
            })
        })
        .ok()??;
        encoder.dimensions = encoder.embed("test")?.len();
        // Profile the fixed probe only, before the session can receive user text.
        if gpu.is_some() {
            let path = encoder.session.get_mut().ok()?.end_profiling().ok()?;
            let trace: Vec<serde_json::Value> =
                serde_json::from_reader(std::fs::File::open(path).ok()?).ok()?;
            if !trace.iter().any(|event| {
                let args = &event["args"];
                args["provider"] == "CUDAExecutionProvider"
                    && args["op_name"].as_str().is_some_and(|name| {
                        name.contains("MatMul") || name.contains("Attention") || name == "Gemm"
                    })
            }) {
                return None;
            }
        }
        Some(encoder)
    }

    /// Bound CPU and queueing. Concurrent callers can fall back to lexical retrieval.
    pub fn embed(&self, text: &str) -> Option<Vec<f32>> {
        let mut ids = vec![self.vocab["[CLS]"]];
        let mut word = String::new();
        for ch in text
            .chars()
            .take(1024)
            .flat_map(char::to_lowercase)
            .chain([' '])
        {
            if ch.is_ascii_alphanumeric() {
                word.push(ch);
                continue;
            }
            if !word.is_empty() {
                let mut rest = word.as_str();
                let start = ids.len();
                while !rest.is_empty() {
                    let len = rest.len().min(64);
                    let Some((end, id)) = (1..=len).rev().find_map(|end| {
                        let token = &rest[..end];
                        let id = if ids.len() == start {
                            self.vocab.get(token)
                        } else {
                            self.vocab.get(&format!("##{token}"))
                        };
                        id.map(|id| (end, *id))
                    }) else {
                        ids.truncate(start);
                        ids.push(self.vocab["[UNK]"]);
                        break;
                    };
                    ids.push(id);
                    rest = &rest[end..];
                }
                word.clear();
            }
            if !ch.is_whitespace() && !ch.is_control() {
                ids.push(
                    *self
                        .vocab
                        .get(&ch.to_string())
                        .unwrap_or(&self.vocab["[UNK]"]),
                );
            }
            if ids.len() >= 127 {
                break;
            }
        }
        ids.truncate(127);
        if ids.len() < 2 {
            return None;
        }
        ids.push(self.vocab["[SEP]"]);
        let n = ids.len();
        let mut session = self.session.try_lock().ok()?;
        let output = session
            .run(ort::inputs![
                "input_ids"=>Tensor::from_array(([1,n],ids)).ok()?,
                "attention_mask"=>Tensor::from_array(([1,n],vec![1i64;n])).ok()?,
                "token_type_ids"=>Tensor::from_array(([1,n],vec![0i64;n])).ok()?
            ])
            .ok()?;
        let (shape, values) = output
            .get("last_hidden_state")?
            .try_extract_tensor::<f32>()
            .ok()?;
        if shape.len() != 3 || shape[0] != 1 || shape[1] != n as i64 {
            return None;
        }
        let mut v = values.get(..usize::try_from(shape[2]).ok()?)?.to_vec();
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !norm.is_finite() || norm < 1e-6 {
            return None;
        }
        v.iter_mut().for_each(|x| *x /= norm);
        Some(v)
    }
}
