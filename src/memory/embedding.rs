// src/memory/embedding.rs

//! Selective embedding generation - Per Documentation "Selective Embedding" principle.
//!
//! "Score content on ingestion. Only embed high-value architectural decisions,
//! not logs/temp data/repeated discussions."
//!
//! Only memories with confidence >= EMBED_THRESHOLD and importance >= EMBED_THRESHOLD
//! receive embeddings. The rest use the hybrid retrieval system (graph + symbolic
//! search) which the architecture intentionally relies on more than embeddings alone.
//!
//! Honesty rule (AGENTS.md: the Candle AI Runtime is built last): the vectors
//! produced here are FNV-1a hash fallbacks, NOT semantic embeddings. Every
//! result carries an [`EmbeddingOrigin::HashFallback`] marker so similarity
//! consumers can never present them as semantic. Only a real inference
//! provider (the `InferenceProvider` trait) may produce
//! [`EmbeddingOrigin::ProviderSemantic`] vectors.

use serde::{Deserialize, Serialize};

/// Minimum confidence and importance for a memory to receive an embedding.
/// Set to 0.3 so default store_memory (0.5/0.5) qualifies.
/// Memories below this on both dimensions are skipped (truly low-value).
const EMBED_THRESHOLD: f32 = 0.3;

/// Dimension for the seeded embedding vectors.
const EMBED_DIM: usize = 128;

/// Honest provenance marker for an embedding vector.
///
/// Per AGENTS.md the Candle AI Runtime is built last, so no semantic embedding
/// provider exists yet: [`lexical_hash_signature`] can only produce
/// [`EmbeddingOrigin::HashFallback`]. [`EmbeddingOrigin::ProviderSemantic`]
/// is reserved for vectors produced by a real `InferenceProvider` path - the
/// only source of semantic vectors. Similarity consumers must never present
/// hash-fallback vectors as semantic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmbeddingOrigin {
    /// Deterministic FNV-1a hash of content chunks. Content-addressable and
    /// stable, but not semantic: cosine similarity between hash vectors
    /// reflects shared byte-chunk structure, not meaning.
    HashFallback,
    /// Produced by a real inference provider. The only origin whose vectors
    /// carry semantic meaning.
    ProviderSemantic,
}

impl EmbeddingOrigin {
    /// Human-readable label for logs, retrieval explanations, and stored
    /// model columns.
    pub fn label(&self) -> &'static str {
        match self {
            EmbeddingOrigin::HashFallback => "hash-based (non-semantic)",
            EmbeddingOrigin::ProviderSemantic => "provider (semantic)",
        }
    }

    /// Whether vectors from this origin carry semantic meaning.
    pub fn is_semantic(&self) -> bool {
        matches!(self, EmbeddingOrigin::ProviderSemantic)
    }
}

/// An embedding vector paired with its honest origin marker, so every
/// similarity consumer knows whether the vector is semantic or not.
#[derive(Debug, Clone)]
pub struct MarkedEmbedding {
    /// Vector components.
    pub values: Vec<f32>,
    /// Honest provenance of `values`.
    pub origin: EmbeddingOrigin,
}

/// Produce a deterministic lexical signature vector from content.
///
/// Uses FNV-1a hashing of content chunks to produce a fixed-dimensional
/// vector. Same content always produces the same vector (deterministic), so
/// identical content yields identical-key vectors: the cosine similarity this
/// feeds measures lexical byte-chunk overlap, never semantic meaning. The
/// result is always marked [`EmbeddingOrigin::HashFallback`]: hash vectors
/// are non-semantic and must not be presented as semantic similarity. Only a
/// real `InferenceProvider` path may produce semantic vectors.
///
/// Per docs: this lexical signal is one input in hybrid retrieval, not the sole signal.
/// Per docs: provenance is preserved via the memory item tags (prov: url, provider, timestamp, query).
/// Signatures are generated from content only; provenance stays in the memory layer.
pub fn lexical_hash_signature(
    content: &str,
    confidence: f32,
    importance: f32,
) -> Option<MarkedEmbedding> {
    // Selective embedding: only high-value content (per docs)
    if confidence < EMBED_THRESHOLD || importance < EMBED_THRESHOLD {
        return None;
    }

    let mut embedding = Vec::with_capacity(EMBED_DIM);
    let content_bytes = content.as_bytes();
    let chunk_size = content_bytes.len().div_ceil(EMBED_DIM);

    for i in 0..EMBED_DIM {
        let chunk_start = i * chunk_size;
        if chunk_start >= content_bytes.len() {
            // Past the end of content: use a zero vector slot.
            embedding.push(0.0);
            continue;
        }
        let chunk_end = (chunk_start + chunk_size).min(content_bytes.len());
        let chunk = &content_bytes[chunk_start..chunk_end];

        // FNV-1a hash of this chunk
        let hash = fnv1a_64(chunk);

        // Normalize hash to [0, 1]
        let normalized = (hash as f32) / (u64::MAX as f32);

        // Scale by average of confidence and importance
        let weighted = normalized * ((confidence + importance) / 2.0);
        embedding.push(weighted);
    }

    Some(MarkedEmbedding {
        values: embedding,
        origin: EmbeddingOrigin::HashFallback,
    })
}

/// FNV-1a 64-bit hash.
/// Simple, fast, deterministic hash for embedding generation.
fn fnv1a_64(data: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 14695981039346656037;
    const FNV_PRIME: u64 = 1099511628211;

    let mut hash = FNV_OFFSET;
    for &byte in data {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

// Tests for lexical_hash_signature live in .agents/scripts/test_suite2/
