//! Generative AI infrastructure, Streaming UI (`streamUI`), Tool Calling & Hybrid RAG Vector Search.
//!
//! Provides AI engineering primitives for Rust web applications:
//! - [`Conversation`] & [`ChatMessage`]: Structured multi-turn prompt management.
//! - [`ToolRegistry`] & [`AiTool`]: Typed tool/function definitions with JSON Schema and dispatch.
//! - [`stream_ui_fragment`] & [`stream_text_sse`]: SSE streaming of LLM tokens and RSX UI components.
//! - [`VectorIndex`] & [`reciprocal_rank_fusion`]: In-memory cosine-similarity vector store and RRF fusion.
//!
//! ## Design
//! This module provides the **infrastructure** for AI-powered applications — it does
//! **not** include a built-in LLM client. Connect your own LLM provider (OpenAI, Anthropic,
//! Ollama, etc.) by feeding responses into [`Conversation`] and streaming tokens via
//! [`stream_text_sse`]. The [`VectorIndex`] is a simple in-memory store suitable for
//! development and small datasets; for production-scale RAG, use a dedicated vector database.

use crate::sse::{sse_channel, sse_response, SseMsg};
use axum::response::Response;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use yav_core::{render_to_string, Node};

// ─────────────────────────────────────────────────────────────────────────────
// 1. Chat Messages & Conversation History
// ─────────────────────────────────────────────────────────────────────────────

/// Role of a participant in an AI conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

/// A single message in a multi-turn LLM conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
            tool_call_id: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
            tool_call_id: None,
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
            tool_call_id: None,
        }
    }
}

/// Manages a multi-turn LLM conversation with token budget estimation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Conversation {
    pub messages: Vec<ChatMessage>,
}

impl Conversation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_system(prompt: impl Into<String>) -> Self {
        Self {
            messages: vec![ChatMessage::system(prompt)],
        }
    }

    pub fn push(&mut self, msg: ChatMessage) {
        self.messages.push(msg);
    }

    /// Estimate token usage (~4 characters per token heuristic).
    pub fn estimated_tokens(&self) -> usize {
        self.messages
            .iter()
            .map(|m| m.content.len().div_ceil(4) + 4)
            .sum()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. AI Tool Calling Registry (`ToolRegistry`)
// ─────────────────────────────────────────────────────────────────────────────

type ToolHandlerFn =
    Arc<dyn Fn(serde_json::Value) -> Result<serde_json::Value, String> + Send + Sync>;

/// Metadata and execution handler for an LLM-callable tool.
#[derive(Clone)]
pub struct AiTool {
    pub name: String,
    pub description: String,
    pub parameters_schema: serde_json::Value,
    handler: ToolHandlerFn,
}

/// Registry of typed functions callable by an AI model or agent.
#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: HashMap<String, AiTool>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a callable tool with its JSON Schema parameters and handler closure.
    pub fn register<F>(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        parameters_schema: serde_json::Value,
        handler: F,
    ) where
        F: Fn(serde_json::Value) -> Result<serde_json::Value, String> + Send + Sync + 'static,
    {
        let n = name.into();
        self.tools.insert(
            n.clone(),
            AiTool {
                name: n,
                description: description.into(),
                parameters_schema,
                handler: Arc::new(handler),
            },
        );
    }

    /// Execute a registered tool by name with JSON arguments.
    pub fn call(&self, name: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let tool = self
            .tools
            .get(name)
            .ok_or_else(|| format!("Unknown AI tool: '{name}'"))?;
        (tool.handler)(args)
    }

    /// Invoke a tool by name (alias for `call`).
    pub fn invoke(&self, name: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        self.call(name, args)
    }

    /// Return metadata for all registered tools.
    pub fn list_tools(&self) -> Vec<serde_json::Value> {
        self.tools
            .values()
            .map(|t| {
                serde_json::json!({
                    "name": t.name,
                    "description": t.description,
                    "parameters_schema": t.parameters_schema,
                })
            })
            .collect()
    }

    /// Export all registered tool definitions in OpenAI / Anthropic `tools` JSON array format.
    pub fn to_openai_tools_json(&self) -> serde_json::Value {
        let list: Vec<serde_json::Value> = self
            .tools
            .values()
            .map(|t| {
                serde_json::json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters_schema,
                    }
                })
            })
            .collect();
        serde_json::Value::Array(list)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 3. Generative UI (`streamUI`) & Token Streaming over SSE
// ─────────────────────────────────────────────────────────────────────────────

/// Format an RSX [`Node`] into a Generative UI SSE message (`event: yav:ui`) that swaps
/// live server-rendered UI components into the chat stream (Vercel AI RSC `streamUI` equivalent).
pub fn stream_ui_fragment(target_selector: &str, node: &Node) -> SseMsg {
    let html = render_to_string(node);
    let payload = serde_json::json!({
        "target": target_selector,
        "html": html,
    });
    SseMsg::new(payload.to_string()).event("yav:ui")
}

/// Stream a sequence of text chunks as Server-Sent Events (`event: yav:token`) followed by `event: done`.
pub fn stream_text_sse(chunks: Vec<String>) -> Response {
    let (tx, stream) = sse_channel(64);
    tokio::spawn(async move {
        for chunk in chunks {
            if tx
                .send(SseMsg::new(chunk).event("yav:token"))
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = tx.send(SseMsg::new("[DONE]").event("done")).await;
    });
    sse_response(stream)
}

/// Stream text tokens from an asynchronous MPSC channel as Server-Sent Events (`event: yav:token`)
/// terminated by `event: done`. This enables real-time token streaming directly from LLM streaming clients.
pub fn stream_text_channel(mut receiver: tokio::sync::mpsc::Receiver<String>) -> Response {
    let (tx, stream) = sse_channel(64);
    tokio::spawn(async move {
        while let Some(chunk) = receiver.recv().await {
            if tx
                .send(SseMsg::new(chunk).event("yav:token"))
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = tx.send(SseMsg::new("[DONE]").event("done")).await;
    });
    sse_response(stream)
}

/// Stream text tokens from an asynchronous stream as Server-Sent Events (`event: yav:token`)
/// terminated by `event: done`.
pub fn stream_text_stream<S>(mut stream: S) -> Response
where
    S: futures_util::Stream<Item = String> + Send + Unpin + 'static,
{
    let (tx, sse_stream) = sse_channel(64);
    tokio::spawn(async move {
        while let Some(chunk) = stream.next().await {
            if tx
                .send(SseMsg::new(chunk).event("yav:token"))
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = tx.send(SseMsg::new("[DONE]").event("done")).await;
    });
    sse_response(sse_stream)
}

// ─────────────────────────────────────────────────────────────────────────────
// 4. Dense Vector Index & Hybrid RAG (Reciprocal Rank Fusion)
// ─────────────────────────────────────────────────────────────────────────────

/// A vector embedding record stored in [`VectorIndex`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorRecord {
    pub id: String,
    pub embedding: Vec<f32>,
    pub metadata: HashMap<String, String>,
}

/// In-memory dense vector store using Cosine Similarity for semantic RAG retrieval.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VectorIndex {
    records: Vec<VectorRecord>,
    pub max_capacity: Option<usize>,
}

impl VectorIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an index bounded by a maximum capacity to prevent unbounded memory usage.
    pub fn with_capacity(max_capacity: usize) -> Self {
        Self {
            records: Vec::with_capacity(max_capacity.min(4096)),
            max_capacity: Some(max_capacity),
        }
    }

    /// Number of vectors stored in the index.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns `true` if the index contains no vectors.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Insert a document embedding vector.
    pub fn insert(
        &mut self,
        id: impl Into<String>,
        embedding: Vec<f32>,
        metadata: HashMap<String, String>,
    ) {
        if let Some(cap) = self.max_capacity {
            if cap > 0 && self.records.len() >= cap {
                self.records.remove(0);
            }
        }
        self.records.push(VectorRecord {
            id: id.into(),
            embedding,
            metadata,
        });
    }

    /// Search the top-`k` most semantically similar records by cosine similarity.
    ///
    /// Uses $O(N + K \log K)$ partial selection instead of a full $O(N \log N)$ sort.
    pub fn search(&self, query_embedding: &[f32], top_k: usize) -> Vec<(String, f32)> {
        if self.records.is_empty() || top_k == 0 {
            return Vec::new();
        }

        let mut scored: Vec<(String, f32)> = self
            .records
            .iter()
            .map(|rec| {
                let sim = cosine_similarity(query_embedding, &rec.embedding);
                (rec.id.clone(), sim)
            })
            .collect();

        let k = top_k.min(scored.len());
        if k < scored.len() {
            scored.select_nth_unstable_by(k - 1, |a, b| {
                b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
            });
            scored.truncate(k);
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored
    }

    /// Persist this vector index to a JSON file atomically so embeddings survive server restarts.
    pub fn save_to_file(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        static SAVE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let seq = SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_path = path.with_extension(format!("tmp.{}.{seq}", std::process::id()));
        std::fs::write(&tmp_path, json)?;
        std::fs::rename(&tmp_path, path)
    }

    /// Load a previously saved vector index from a JSON file.
    pub fn load_from_file(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        let raw = std::fs::read(path)?;
        serde_json::from_slice(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}

/// Compute cosine similarity between two vectors (`-1.0..=1.0`).
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0_f32;
    let mut norm_a = 0.0_f32;
    let mut norm_b = 0.0_f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom <= f32::EPSILON {
        0.0
    } else {
        dot / denom
    }
}

/// Combine lexical BM25 rankings (`SearchIndex`) and semantic vector rankings (`VectorIndex`)
/// using Reciprocal Rank Fusion ($\text{RRF}(d) = \sum \frac{1}{k + \text{rank}(d)}$).
pub fn reciprocal_rank_fusion(
    bm25_doc_ids: &[String],
    vector_doc_ids: &[String],
    k_constant: usize,
) -> Vec<(String, f64)> {
    let k = k_constant.max(1) as f64;
    let mut rrf_scores: HashMap<String, f64> = HashMap::new();

    for (rank, doc_id) in bm25_doc_ids.iter().enumerate() {
        *rrf_scores.entry(doc_id.clone()).or_insert(0.0) += 1.0 / (k + (rank + 1) as f64);
    }
    for (rank, doc_id) in vector_doc_ids.iter().enumerate() {
        *rrf_scores.entry(doc_id.clone()).or_insert(0.0) += 1.0 / (k + (rank + 1) as f64);
    }

    let mut merged: Vec<(String, f64)> = rrf_scores.into_iter().collect();
    merged.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    merged
}

// ─────────────────────────────────────────────────────────────────────────────
// 5. Semantic Chunking, Local Embeddings, Re-ranking & Citation Tracking
// ─────────────────────────────────────────────────────────────────────────────

/// A semantically bounded document chunk produced by [`SemanticChunker`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextChunk {
    pub doc_id: String,
    pub chunk_index: usize,
    pub start_char: usize,
    pub end_char: usize,
    pub heading: Option<String>,
    pub text: String,
}

/// Splits Markdown or plain documents along heading, paragraph, and sentence
/// boundaries with configurable overlap.
#[derive(Debug, Clone)]
pub struct SemanticChunker {
    pub max_chars: usize,
    pub overlap_chars: usize,
}

impl Default for SemanticChunker {
    fn default() -> Self {
        Self {
            max_chars: 800,
            overlap_chars: 120,
        }
    }
}

impl SemanticChunker {
    pub fn new(max_chars: usize, overlap_chars: usize) -> Self {
        Self {
            max_chars: max_chars.max(64),
            overlap_chars: overlap_chars.min(max_chars / 2),
        }
    }

    /// Split a document into overlapping semantic chunks, preserving the latest Markdown heading.
    pub fn chunk(&self, doc_id: &str, content: &str) -> Vec<TextChunk> {
        let mut chunks = Vec::new();
        let mut current_heading: Option<String> = None;
        let mut buf = String::new();
        let mut chunk_start = 0usize;
        let mut cursor = 0usize;

        for line in content.split_inclusive('\n') {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                if !buf.trim().is_empty() {
                    let idx = chunks.len();
                    chunks.push(TextChunk {
                        doc_id: doc_id.to_string(),
                        chunk_index: idx,
                        start_char: chunk_start,
                        end_char: cursor,
                        heading: current_heading.clone(),
                        text: buf.trim().to_string(),
                    });
                    buf.clear();
                    chunk_start = cursor;
                }
                current_heading = Some(trimmed.trim_start_matches('#').trim().to_string());
            }

            if buf.len() + line.len() > self.max_chars && !buf.trim().is_empty() {
                let idx = chunks.len();
                let text = buf.trim().to_string();
                let overlap = if self.overlap_chars > 0 && text.len() > self.overlap_chars {
                    let tail_idx = text
                        .char_indices()
                        .rev()
                        .take(self.overlap_chars)
                        .last()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    text[tail_idx..].to_string()
                } else {
                    String::new()
                };
                chunks.push(TextChunk {
                    doc_id: doc_id.to_string(),
                    chunk_index: idx,
                    start_char: chunk_start,
                    end_char: cursor,
                    heading: current_heading.clone(),
                    text,
                });
                buf = overlap;
                if !buf.is_empty() && !buf.ends_with('\n') {
                    buf.push('\n');
                }
                chunk_start = cursor.saturating_sub(buf.len());
            }

            buf.push_str(line);
            cursor += line.len();
        }

        if !buf.trim().is_empty() {
            let idx = chunks.len();
            chunks.push(TextChunk {
                doc_id: doc_id.to_string(),
                chunk_index: idx,
                start_char: chunk_start,
                end_char: cursor,
                heading: current_heading,
                text: buf.trim().to_string(),
            });
        }

        chunks
    }
}

/// Trait for embedding text locally or via external models (e.g. `candle`/`ort` adapters).
pub trait Embedder: Send + Sync {
    fn dimensions(&self) -> usize;
    fn embed(&self, text: &str) -> Vec<f32>;
}

/// Pure-Rust deterministic feature-hashing n-gram embedder (zero external API required).
#[derive(Debug, Clone)]
pub struct LocalHashEmbedder {
    dim: usize,
}

impl Default for LocalHashEmbedder {
    fn default() -> Self {
        Self { dim: 128 }
    }
}

impl LocalHashEmbedder {
    pub fn new(dimensions: usize) -> Self {
        Self {
            dim: dimensions.max(16),
        }
    }

    fn fnv1a(bytes: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

impl Embedder for LocalHashEmbedder {
    fn dimensions(&self) -> usize {
        self.dim
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        let mut vec = vec![0.0_f32; self.dim];
        let lower = text.to_ascii_lowercase();
        for token in lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| t.len() >= 2)
        {
            let h = Self::fnv1a(token.as_bytes());
            let idx = (h as usize) % self.dim;
            let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
            vec[idx] += sign;
            // Character trigrams for subword robustness
            let bytes = token.as_bytes();
            if bytes.len() >= 3 {
                for w in bytes.windows(3) {
                    let th = Self::fnv1a(w);
                    let tidx = (th as usize) % self.dim;
                    vec[tidx] += 0.5 * if (th >> 63) == 0 { 1.0 } else { -1.0 };
                }
            }
        }
        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > f32::EPSILON {
            for x in &mut vec {
                *x /= norm;
            }
        }
        vec
    }
}

/// Re-rank candidate chunks using keyword overlap + vector score (hybrid relevance boost).
pub fn rerank_hybrid(
    query: &str,
    candidates: &[(TextChunk, f32)],
    keyword_weight: f32,
) -> Vec<(TextChunk, f32)> {
    let q_terms: Vec<String> = query
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(ToString::to_string)
        .collect();

    let mut scored: Vec<(TextChunk, f32)> = candidates
        .iter()
        .map(|(chunk, base_score)| {
            let lower = chunk.text.to_ascii_lowercase();
            let hits = if q_terms.is_empty() {
                0.0
            } else {
                q_terms
                    .iter()
                    .filter(|t| lower.contains(t.as_str()))
                    .count() as f32
                    / q_terms.len() as f32
            };
            let combined = *base_score * (1.0 - keyword_weight.clamp(0.0, 1.0))
                + hits * keyword_weight.clamp(0.0, 1.0);
            (chunk.clone(), combined)
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

/// Citation pointing back to a retrieved [`TextChunk`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCitation {
    pub index: usize,
    pub doc_id: String,
    pub chunk_index: usize,
    pub heading: Option<String>,
    pub excerpt: String,
}

/// Grounded RAG response paired with verifiable [`SourceCitation`] entries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitedAnswer {
    pub answer: String,
    pub citations: Vec<SourceCitation>,
}

impl CitedAnswer {
    /// Build a cited answer from retrieved chunks, formatting `[1]`, `[2]` references.
    pub fn from_chunks(answer: impl Into<String>, chunks: &[TextChunk]) -> Self {
        let citations = chunks
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let excerpt = c.text.chars().take(120).collect::<String>();
                SourceCitation {
                    index: i + 1,
                    doc_id: c.doc_id.clone(),
                    chunk_index: c.chunk_index,
                    heading: c.heading.clone(),
                    excerpt,
                }
            })
            .collect();
        Self {
            answer: answer.into(),
            citations,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ai_tools_vector_search_and_rrf_fusion() {
        let mut tools = ToolRegistry::new();
        tools.register(
            "get_weather",
            "Fetch current weather for a city",
            serde_json::json!({"type": "object", "properties": {"city": {"type": "string"}}}),
            |args| {
                let city = args.get("city").and_then(|v| v.as_str()).unwrap_or("Paris");
                Ok(serde_json::json!({ "city": city, "temp_c": 22 }))
            },
        );

        let res = tools
            .call("get_weather", serde_json::json!({"city": "Tokyo"}))
            .unwrap();
        assert_eq!(res["city"], "Tokyo");
        assert_eq!(res["temp_c"], 22);

        let mut vec_idx = VectorIndex::new();
        vec_idx.insert("doc_rust", vec![0.9, 0.1, 0.0], HashMap::new());
        vec_idx.insert("doc_cooking", vec![0.0, 0.1, 0.9], HashMap::new());

        let top = vec_idx.search(&[1.0, 0.0, 0.0], 1);
        assert_eq!(top[0].0, "doc_rust");

        let fused = reciprocal_rank_fusion(
            &["doc_a".to_string(), "doc_b".to_string()],
            &["doc_b".to_string(), "doc_c".to_string()],
            60,
        );
        // doc_b appears in both lists so it ranks #1
        assert_eq!(fused[0].0, "doc_b");
    }

    #[test]
    fn test_vector_index_bounded_capacity() {
        let mut idx = VectorIndex::with_capacity(2);
        idx.insert("doc_1", vec![1.0, 0.0], HashMap::new());
        idx.insert("doc_2", vec![0.0, 1.0], HashMap::new());
        assert_eq!(idx.len(), 2);

        // Third insert evicts the oldest entry ("doc_1")
        idx.insert("doc_3", vec![0.5, 0.5], HashMap::new());
        assert_eq!(idx.len(), 2);

        let res = idx.search(&[1.0, 0.0], 10);
        assert_eq!(res.len(), 2);
        // doc_1 should no longer be present
        assert!(res.iter().all(|(id, _)| id != "doc_1"));
    }

    #[tokio::test]
    async fn test_stream_text_channel() {
        let (tx, rx) = tokio::sync::mpsc::channel(10);
        tokio::spawn(async move {
            tx.send("Bonjour ".to_string()).await.unwrap();
            tx.send("le monde!".to_string()).await.unwrap();
        });

        let resp = stream_text_channel(rx);
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
    }

    #[test]
    fn test_semantic_chunking_local_embedder_rerank_and_citations() {
        let doc = "# Auth\nYav supports JWT and OIDC sessions.\n\n# Caching\nSSR cache stores rendered HTML shells.";
        let chunker = SemanticChunker::new(80, 16);
        let chunks = chunker.chunk("guide.md", doc);
        assert!(chunks.len() >= 2);
        assert_eq!(chunks[0].heading.as_deref(), Some("Auth"));

        let embedder = LocalHashEmbedder::default();
        let q_vec = embedder.embed("JWT OIDC sessions");
        assert_eq!(q_vec.len(), 128);

        let scored: Vec<(TextChunk, f32)> = chunks
            .iter()
            .map(|c| {
                let cv = embedder.embed(&c.text);
                (c.clone(), cosine_similarity(&q_vec, &cv))
            })
            .collect();
        let reranked = rerank_hybrid("JWT OIDC", &scored, 0.4);
        assert_eq!(reranked[0].0.heading.as_deref(), Some("Auth"));

        let cited = CitedAnswer::from_chunks("Use JWT [1].", &[reranked[0].0.clone()]);
        assert_eq!(cited.citations.len(), 1);
        assert_eq!(cited.citations[0].doc_id, "guide.md");
    }
}
