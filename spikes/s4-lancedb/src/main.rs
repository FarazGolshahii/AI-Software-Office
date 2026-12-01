//! S4, primary candidate: embedded LanceDB with the same synthetic 384-dimension vectors as
//! the sqlite-vec spike, flat (exact) search, top-10.
//!
//! Usage: `s4-lancedb <dir>` (the directory is wiped first).

use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use futures_util::TryStreamExt;
use lancedb::arrow::arrow_array::types::Float32Type;
use lancedb::arrow::arrow_array::{FixedSizeListArray, Int32Array, RecordBatch};
use lancedb::arrow::arrow_schema::{DataType, Field, Schema};
use lancedb::query::{ExecutableQuery, QueryBase};

const DIM: usize = 384;

#[tokio::main]
async fn main() -> Result<()> {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "lancedb-data".into());
    let _ = std::fs::remove_dir_all(&dir);
    println!("start: {}", memstat::now());
    let db = lancedb::connect(&dir).execute().await?;
    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15);
    for n in [2_500i32, 10_000, 50_000] {
        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new(
                "vector",
                DataType::FixedSizeList(
                    Arc::new(Field::new("item", DataType::Float32, true)),
                    DIM as i32,
                ),
                true,
            ),
        ]));
        let vectors = FixedSizeListArray::from_iter_primitive::<Float32Type, _, _>(
            (0..n).map(|_| Some(rng.unit_vector().into_iter().map(Some).collect::<Vec<_>>())),
            DIM as i32,
        );
        let batch = RecordBatch::try_new(
            schema,
            vec![
                Arc::new(Int32Array::from_iter_values(0..n)),
                Arc::new(vectors),
            ],
        )?;
        let t = Instant::now();
        let table = db
            .create_table(format!("chunks_{n}"), batch)
            .execute()
            .await?;
        let insert_ms = t.elapsed().as_secs_f64() * 1e3;

        let mut samples = Vec::new();
        for i in 0..120 {
            let probe = rng.unit_vector();
            let t = Instant::now();
            let batches: Vec<RecordBatch> = table
                .query()
                .nearest_to(probe.as_slice())?
                .limit(10)
                .execute()
                .await?
                .try_collect()
                .await?;
            let elapsed = t.elapsed().as_secs_f64() * 1e3;
            assert_eq!(batches.iter().map(RecordBatch::num_rows).sum::<usize>(), 10);
            if i >= 20 {
                samples.push(elapsed);
            }
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "LanceDB: {n:>6} vectors | insert {insert_ms:>7.0} ms | top-10 p50 {:>6.2} ms, p95 {:>6.2} ms | {}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
            memstat::now()
        );
    }
    Ok(())
}

/// Same deterministic PRNG as the sqlite-vec spike.
struct XorShift(u64);

impl XorShift {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    }

    fn unit_vector(&mut self) -> Vec<f32> {
        let v: Vec<f32> = (0..DIM).map(|_| self.next_f32()).collect();
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.into_iter().map(|x| x / norm).collect()
    }
}
