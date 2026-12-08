use std::collections::HashMap;
use std::hash::Hash;

use crate::IndexError;

/// Abstraction for local vector embedding engines (to be implemented with `fastembed-rs` in Phase 5).
pub trait EmbeddingEngine: Send + Sync {
    fn model_name(&self) -> &str;
    fn dim(&self) -> usize;
    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, IndexError>;
}

/// Default no-op embedding engine used before Phase 5 vector search is enabled.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopEmbeddingEngine;

impl EmbeddingEngine for NoopEmbeddingEngine {
    fn model_name(&self) -> &str {
        "noop"
    }

    fn dim(&self) -> usize {
        0
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, IndexError> {
        Ok(vec![Vec::new(); texts.len()])
    }
}

/// Reciprocal Rank Fusion (RRF) for combining FTS5 and vector search rankings in Phase 5.
/// `k` is typically `60.0`.
pub fn reciprocal_rank_fusion<T: Eq + Hash + Clone>(
    ranked_lists: &[&[T]],
    k: f64,
) -> Vec<(T, f64)> {
    let mut scores: HashMap<T, f64> = HashMap::new();
    for list in ranked_lists {
        for (rank_zero, item) in list.iter().enumerate() {
            let contribution = 1.0 / (k + (rank_zero as f64) + 1.0);
            *scores.entry(item.clone()).or_insert(0.0) += contribution;
        }
    }
    let mut out: Vec<(T, f64)> = scores.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}
