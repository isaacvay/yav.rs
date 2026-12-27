//! Full-text BM25 search engine powered by [`tantivy`] (`feature = "tantivy-search"`).
//!
//! Provides disk-persisted or in-memory inverted full-text indexing with
//! BM25 scoring, query parsing, and safe HTML-escaped highlighted snippets.

#![cfg(feature = "tantivy-search")]

use std::path::Path;

use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{
    Field, IndexRecordOption, Schema, TextFieldIndexing, TextOptions, Value, STORED, STRING,
};
use tantivy::snippet::SnippetGenerator;
use tantivy::{doc, Index, IndexWriter, TantivyDocument};

use crate::search::{SearchDoc, SearchHit};

/// Tantivy-backed BM25 search index mirroring [`crate::search::SearchIndex`].
pub struct TantivySearchIndex {
    index: Index,
    id_field: Field,
    title_field: Field,
    url_field: Field,
    body_field: Field,
    tags_field: Field,
}

impl TantivySearchIndex {
    fn build_schema() -> (Schema, Field, Field, Field, Field, Field) {
        let mut builder = Schema::builder();
        let text_opts = TextOptions::default()
            .set_indexing_options(
                TextFieldIndexing::default()
                    .set_tokenizer("default")
                    .set_index_option(IndexRecordOption::WithFreqsAndPositions),
            )
            .set_stored();
        let id_field = builder.add_text_field("id", STRING | STORED);
        let title_field = builder.add_text_field("title", text_opts.clone());
        let url_field = builder.add_text_field("url", STRING | STORED);
        let body_field = builder.add_text_field("body", text_opts.clone());
        let tags_field = builder.add_text_field("tags", text_opts);
        (
            builder.build(),
            id_field,
            title_field,
            url_field,
            body_field,
            tags_field,
        )
    }

    /// Create a fresh in-memory Tantivy index (great for SSG builds or tests).
    #[must_use]
    pub fn in_memory() -> Self {
        let (schema, id_field, title_field, url_field, body_field, tags_field) =
            Self::build_schema();
        let index = Index::create_in_ram(schema);
        Self {
            index,
            id_field,
            title_field,
            url_field,
            body_field,
            tags_field,
        }
    }

    /// Open an existing Tantivy directory index or create a new one at `dir`.
    pub fn open_or_create_dir(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("Failed creating index dir: {e}"))?;
        let (schema, id_field, title_field, url_field, body_field, tags_field) =
            Self::build_schema();
        let index = if dir.join("meta.json").exists() {
            Index::open_in_dir(dir).map_err(|e| format!("Failed opening Tantivy index: {e}"))?
        } else {
            Index::create_in_dir(dir, schema)
                .map_err(|e| format!("Failed creating Tantivy index: {e}"))?
        };
        Ok(Self {
            index,
            id_field,
            title_field,
            url_field,
            body_field,
            tags_field,
        })
    }

    /// Index a batch of [`SearchDoc`] documents and commit immediately.
    pub fn add_documents(&self, docs: &[SearchDoc]) -> Result<(), String> {
        let mut writer: IndexWriter = self
            .index
            .writer(16 * 1024 * 1024)
            .map_err(|e| format!("Failed opening Tantivy writer: {e}"))?;
        for doc in docs {
            let joined_tags = doc.tags.join(" ");
            writer
                .add_document(doc!(
                    self.id_field => doc.id.as_str(),
                    self.title_field => doc.title.as_str(),
                    self.url_field => doc.url.as_str(),
                    self.body_field => doc.body.as_str(),
                    self.tags_field => joined_tags.as_str(),
                ))
                .map_err(|e| format!("Failed adding document '{}': {e}", doc.id))?;
        }
        writer
            .commit()
            .map_err(|e| format!("Failed committing Tantivy index: {e}"))?;
        Ok(())
    }

    /// Query the index with BM25 ranking and title boosting.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let reader = self
            .index
            .reader()
            .map_err(|e| format!("Failed creating Tantivy reader: {e}"))?;
        let searcher = reader.searcher();
        let mut qp = QueryParser::for_index(
            &self.index,
            vec![self.title_field, self.body_field, self.tags_field],
        );
        qp.set_field_boost(self.title_field, 3.0);
        qp.set_field_boost(self.tags_field, 2.0);
        let parsed = qp
            .parse_query(trimmed)
            .map_err(|e| format!("Invalid Tantivy query '{trimmed}': {e}"))?;
        let snippet_gen = SnippetGenerator::create(&searcher, &*parsed, self.body_field)
            .map_err(|e| format!("Failed building snippet generator: {e}"))?;
        let top_docs = searcher
            .search(&parsed, &TopDocs::with_limit(limit).order_by_score())
            .map_err(|e| format!("Tantivy search failed: {e}"))?;

        let mut hits = Vec::with_capacity(top_docs.len());
        for (score, addr) in top_docs {
            let doc: TantivyDocument = searcher
                .doc(addr)
                .map_err(|e| format!("Failed fetching Tantivy document: {e}"))?;
            let get_str = |field: Field| -> String {
                doc.get_first(field)
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            let snippet_html = snippet_gen
                .snippet_from_doc(&doc)
                .to_html()
                .replace("<b>", "<mark>")
                .replace("</b>", "</mark>");
            hits.push(SearchHit {
                id: get_str(self.id_field),
                title: get_str(self.title_field),
                url: get_str(self.url_field),
                score: f64::from(score),
                snippet_html,
            });
        }
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tantivy_search_ranks_and_highlights_results() {
        let index = TantivySearchIndex::in_memory();
        index
            .add_documents(&[
                SearchDoc {
                    id: "routing".into(),
                    title: "File-System Routing in Yav".into(),
                    url: "/docs/routing".into(),
                    body: "Define dynamic segments and nested layouts without boilerplate.".into(),
                    tags: vec!["router".into(), "ssr".into()],
                },
                SearchDoc {
                    id: "security".into(),
                    title: "CSP Nonces and Auth".into(),
                    url: "/docs/security".into(),
                    body: "Strict Content-Security-Policy protects rendered HTML templates.".into(),
                    tags: vec!["security".into()],
                },
            ])
            .unwrap();
        let hits = index.search("routing dynamic", 5).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].id, "routing");
        assert!(hits[0].snippet_html.contains("<mark>"));
    }
}
