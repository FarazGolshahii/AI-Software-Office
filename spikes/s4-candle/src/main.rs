//! S4, local embeddings with candle: a BERT encoder with the bge-small-en-v1.5 shape
//! (384 hidden, 12 layers, 33 M parameters) plus a WordPiece tokenizer.
//!
//! The weights are zeros. The real ones (about 130 MB) are downloaded on first use (plan
//! P4.1); speed, memory and binary size do not depend on the weight values.
//!
//! Usage: `s4-candle`.

use std::time::Instant;

use anyhow::Result;
use candle_core::{DType, Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use tokenizers::Tokenizer;
use tokenizers::models::wordpiece::WordPiece;
use tokenizers::normalizers::BertNormalizer;
use tokenizers::pre_tokenizers::bert::BertPreTokenizer;

const CONFIG: &str = r#"{
  "vocab_size": 30522, "hidden_size": 384, "num_hidden_layers": 12,
  "num_attention_heads": 12, "intermediate_size": 1536, "hidden_act": "gelu",
  "hidden_dropout_prob": 0.1, "max_position_embeddings": 512, "type_vocab_size": 2,
  "initializer_range": 0.02, "layer_norm_eps": 1e-12, "pad_token_id": 0,
  "position_embedding_type": "absolute", "use_cache": true, "model_type": "bert"
}"#;

fn main() -> Result<()> {
    println!("start: {}", memstat::now());
    let device = Device::Cpu;

    // Tokenizer: a WordPiece model with a small synthetic vocabulary, so the code path and
    // its binary size are real even though the vocabulary is not.
    let mut vocab: ahash::AHashMap<String, u32> = ahash::AHashMap::new();
    for (i, token) in ["[PAD]", "[UNK]", "[CLS]", "[SEP]"].iter().enumerate() {
        vocab.insert((*token).into(), i as u32);
    }
    for word in
        "pub fn let mut use impl struct enum match return self x u32 wrapping mul".split(' ')
    {
        let id = vocab.len() as u32;
        vocab.entry(word.into()).or_insert(id);
    }
    let wordpiece = WordPiece::builder()
        .vocab(vocab)
        .unk_token("[UNK]".into())
        .build()
        .map_err(anyhow::Error::msg)?;
    let mut tokenizer = Tokenizer::new(wordpiece);
    tokenizer.with_normalizer(Some(BertNormalizer::default()));
    tokenizer.with_pre_tokenizer(Some(BertPreTokenizer));
    let chunk: String = (0..40)
        .map(|l| format!("pub fn f_{l}(x: u32) -> u32 {{ x.wrapping_mul({l}) + 7 }}\n"))
        .collect();
    let chunks: Vec<String> = (0..2_000).map(|_| chunk.clone()).collect();
    let t = Instant::now();
    let encodings = tokenizer
        .encode_batch(chunks.iter().map(String::as_str).collect::<Vec<_>>(), true)
        .map_err(anyhow::Error::msg)?;
    println!(
        "tokenize 2,000 chunks of 40 lines: {:.0} ms ({} tokens per chunk before truncation)",
        t.elapsed().as_secs_f64() * 1e3,
        encodings[0].len()
    );

    let t = Instant::now();
    let config: Config = serde_json::from_str(CONFIG)?;
    let model = BertModel::load(VarBuilder::zeros(DType::F32, &device), &config)?;
    println!(
        "model loaded in {:.0} ms: {}",
        t.elapsed().as_secs_f64() * 1e3,
        memstat::now()
    );

    for (batch, seq) in [(1, 128), (8, 256), (32, 256)] {
        let ids = Tensor::zeros((batch, seq), DType::U32, &device)?;
        let type_ids = ids.zeros_like()?;
        let mask = Tensor::ones((batch, seq), DType::U32, &device)?;
        model.forward(&ids, &type_ids, Some(&mask))?; // warm-up
        let runs = 3;
        let t = Instant::now();
        for _ in 0..runs {
            let hidden = model.forward(&ids, &type_ids, Some(&mask))?;
            let cls = hidden.i((.., 0))?; // CLS pooling, as bge does
            assert_eq!(cls.dims(), &[batch, 384]);
        }
        let per_chunk = t.elapsed().as_secs_f64() * 1e3 / (runs * batch) as f64;
        println!(
            "embed batch {batch:>2} x {seq} tokens: {per_chunk:.1} ms per chunk; {}",
            memstat::now()
        );
    }
    drop(model);
    println!("after dropping the model: {}", memstat::now());
    Ok(())
}
