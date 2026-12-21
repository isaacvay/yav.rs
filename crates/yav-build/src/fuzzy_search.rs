//! Phonetic & Typo-Tolerant Fuzzy Search Engine.
//!
//! Provides Damerau-Levenshtein distance, Soundex/Metaphone phonetic encoding,
//! and typo-tolerant query matching with "Did you mean?" suggestions.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// Computes the Damerau-Levenshtein edit distance between two strings,
/// accounting for insertions, deletions, substitutions, and transpositions.
#[must_use]
pub fn damerau_levenshtein(s1: &str, s2: &str) -> usize {
    let chars1: Vec<char> = s1.chars().collect();
    let chars2: Vec<char> = s2.chars().collect();

    let len1 = chars1.len();
    let len2 = chars2.len();

    if len1 == 0 {
        return len2;
    }
    if len2 == 0 {
        return len1;
    }

    let mut d = vec![vec![0usize; len2 + 1]; len1 + 1];

    for (i, row) in d.iter_mut().enumerate().take(len1 + 1) {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate().take(len2 + 1) {
        *cell = j;
    }

    for i in 1..=len1 {
        for j in 1..=len2 {
            let cost = if chars1[i - 1] == chars2[j - 1] { 0 } else { 1 };

            d[i][j] = (d[i - 1][j] + 1) // deletion
                .min(d[i][j - 1] + 1) // insertion
                .min(d[i - 1][j - 1] + cost); // substitution

            // Transposition check
            if i > 1 && j > 1 && chars1[i - 1] == chars2[j - 2] && chars1[i - 2] == chars2[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }

    d[len1][len2]
}

/// Compute American Soundex phonetic encoding of a word (e.g. "Robert" -> "R163").
#[must_use]
pub fn soundex(word: &str) -> String {
    let word = word.trim().to_uppercase();
    let chars: Vec<char> = word.chars().filter(|c| c.is_ascii_alphabetic()).collect();

    if chars.is_empty() {
        return "0000".to_string();
    }

    let first = chars[0];
    let mut code = String::with_capacity(4);
    code.push(first);

    let map_char = |c: char| -> char {
        match c {
            'B' | 'F' | 'P' | 'V' => '1',
            'C' | 'G' | 'J' | 'K' | 'Q' | 'S' | 'X' | 'Z' => '2',
            'D' | 'T' => '3',
            'L' => '4',
            'M' | 'N' => '5',
            'R' => '6',
            _ => '0',
        }
    };

    let mut prev_code = map_char(first);

    for &c in &chars[1..] {
        let cur = map_char(c);
        if cur != '0' && cur != prev_code {
            code.push(cur);
            if code.len() == 4 {
                break;
            }
        }
        if cur != '0' || c == 'H' || c == 'W' {
            prev_code = cur;
        }
    }

    while code.len() < 4 {
        code.push('0');
    }

    code
}

/// A matched search hit with score and distance metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FuzzyMatch {
    /// Document or term ID.
    pub id: String,
    /// Term text.
    pub text: String,
    /// Minimum edit distance from query.
    pub distance: usize,
    /// Whether matched phonetically.
    pub phonetic_match: bool,
    /// Overall relevance score (higher is better, 0.0..=1.0).
    pub score: f32,
}

/// A ranked full-text BM25 hit with an HTML-escaped highlighted snippet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bm25Match {
    /// Document identifier.
    pub id: String,
    /// Okapi BM25 relevance score (higher is better).
    pub score: f64,
    /// HTML-escaped excerpt wrapping matched tokens in `<mark>...</mark>`.
    pub snippet: String,
}

fn tokenize_search_terms(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter_map(|raw| {
            let clean = raw.to_lowercase();
            if clean.chars().count() >= 2 {
                Some(clean)
            } else {
                None
            }
        })
        .collect()
}

fn escape_html_minimal(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Fast in-memory typo-tolerant search index with phonetic clustering and
/// inverted-index Okapi BM25 full-text ranking.
#[derive(Debug, Clone, Default)]
pub struct FuzzySearchIndex {
    /// Map of term -> document IDs
    terms: HashMap<String, HashSet<String>>,
    /// Inverted posting list: term -> `(doc_id, term_frequency)`
    postings: HashMap<String, Vec<(String, usize)>>,
    /// Token count per indexed document
    doc_lens: HashMap<String, usize>,
    /// Cumulative token count across all documents
    total_tokens: usize,
    /// Map of soundex phonetic code -> list of terms
    phonetic_map: HashMap<String, Vec<String>>,
    /// All indexed documents (id -> text)
    docs: HashMap<String, String>,
}

impl FuzzySearchIndex {
    /// Create a new empty fuzzy search index.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a document to the index (updating inverted BM25 postings and phonetic clusters).
    pub fn add(&mut self, id: impl Into<String>, content: impl Into<String>) {
        let id_str = id.into();
        let content_str = content.into();

        // Remove previous length/postings when replacing an existing document ID.
        if let Some(prev_len) = self.doc_lens.remove(&id_str) {
            self.total_tokens = self.total_tokens.saturating_sub(prev_len);
            for list in self.postings.values_mut() {
                list.retain(|(d, _)| d != &id_str);
            }
            for set in self.terms.values_mut() {
                set.remove(&id_str);
            }
        }

        let tokens = tokenize_search_terms(&content_str);
        let mut tf_map: HashMap<String, usize> = HashMap::new();
        for tok in &tokens {
            *tf_map.entry(tok.clone()).or_insert(0) += 1;
        }
        self.total_tokens = self.total_tokens.saturating_add(tokens.len());
        self.doc_lens.insert(id_str.clone(), tokens.len());

        for (clean, tf) in tf_map {
            self.terms
                .entry(clean.clone())
                .or_default()
                .insert(id_str.clone());
            self.postings
                .entry(clean.clone())
                .or_default()
                .push((id_str.clone(), tf));

            let snd = soundex(&clean);
            let list = self.phonetic_map.entry(snd).or_default();
            if !list.contains(&clean) {
                list.push(clean);
            }
        }

        self.docs.insert(id_str, content_str);
    }

    /// Rank documents against `query` using Okapi BM25 (`k1 = 1.2`, `b = 0.75`)
    /// and return HTML-escaped snippets highlighting matched query tokens.
    #[must_use]
    pub fn search_bm25(&self, query: &str, limit: usize) -> Vec<Bm25Match> {
        const K1: f64 = 1.2;
        const B: f64 = 0.75;

        let n_docs = self.docs.len() as f64;
        if n_docs == 0.0 || limit == 0 {
            return Vec::new();
        }
        let avg_dl = (self.total_tokens as f64 / n_docs).max(1.0);
        let query_terms: Vec<String> = {
            let mut seen = HashSet::new();
            tokenize_search_terms(query)
                .into_iter()
                .filter(|t| seen.insert(t.clone()))
                .collect()
        };
        if query_terms.is_empty() {
            return Vec::new();
        }

        let mut scores: HashMap<&str, f64> = HashMap::new();
        for term in &query_terms {
            let Some(plist) = self.postings.get(term) else {
                continue;
            };
            let df = plist.len() as f64;
            let idf = (((n_docs - df + 0.5) / (df + 0.5)) + 1.0).ln();
            for (doc_id, tf) in plist {
                let dl = self.doc_lens.get(doc_id).copied().unwrap_or(1) as f64;
                let tf_f = *tf as f64;
                let denom = tf_f + K1 * (1.0 - B + B * (dl / avg_dl));
                *scores.entry(doc_id.as_str()).or_insert(0.0) +=
                    idf * ((tf_f * (K1 + 1.0)) / denom);
            }
        }

        let term_set: HashSet<&str> = query_terms.iter().map(String::as_str).collect();
        let mut hits: Vec<Bm25Match> = scores
            .into_iter()
            .map(|(doc_id, score)| {
                let text = self.docs.get(doc_id).map(String::as_str).unwrap_or("");
                let snippet = build_highlighted_snippet(text, &term_set, 160);
                Bm25Match {
                    id: doc_id.to_string(),
                    score,
                    snippet,
                }
            })
            .collect();

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
        hits.truncate(limit);
        hits
    }

    /// Search the index with typo tolerance (max edit distance) and phonetic fallbacks.
    #[must_use]
    pub fn search(&self, query: &str, max_distance: usize, limit: usize) -> Vec<FuzzyMatch> {
        let query_clean: String = query
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(64)
            .collect();

        if query_clean.is_empty() {
            return Vec::new();
        }

        let query_soundex = soundex(&query_clean);
        let phonetic_set: HashSet<&str> = self
            .phonetic_map
            .get(&query_soundex)
            .map(|v| v.iter().map(String::as_str).collect())
            .unwrap_or_default();
        let mut matches = Vec::new();
        let max_len_diff = max_distance.saturating_mul(2) + 2;

        // 1. Direct, bounded Levenshtein, and indexed phonetic lookup
        for term in self.terms.keys() {
            let is_phonetic = phonetic_set.contains(term.as_str());
            if !is_phonetic
                && term.chars().count().abs_diff(query_clean.chars().count()) > max_len_diff
            {
                continue;
            }
            let dist = damerau_levenshtein(&query_clean, term);

            if dist <= max_distance || is_phonetic {
                let max_len = query_clean.len().max(term.len());
                let score = if dist == 0 {
                    1.0
                } else {
                    let base = 1.0 - (dist as f32 / max_len as f32);
                    if is_phonetic {
                        (base + 0.15).min(0.95)
                    } else {
                        base
                    }
                };

                for doc_id in &self.terms[term] {
                    matches.push(FuzzyMatch {
                        id: doc_id.clone(),
                        text: term.clone(),
                        distance: dist,
                        phonetic_match: is_phonetic,
                        score,
                    });
                }
            }
        }

        // Sort descending by score, ascending by distance
        matches.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.distance.cmp(&b.distance))
        });

        matches.truncate(limit);
        matches
    }

    /// Generate an intelligent "Did you mean?" suggestion for a misspelled query.
    #[must_use]
    pub fn suggest_did_you_mean(&self, query: &str) -> Option<String> {
        let query_clean = query.to_lowercase();
        if self.terms.contains_key(&query_clean) {
            return None; // Exact match exists, no suggestion needed
        }

        let hits = self.search(&query_clean, 2, 1);
        hits.into_iter().next().map(|h| h.text)
    }
}

/// Standalone helper to find the best candidate match for a query.
fn build_highlighted_snippet(text: &str, terms: &HashSet<&str>, max_chars: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }
    let first_hit = words
        .iter()
        .position(|w| {
            let clean: String = w
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            terms.contains(clean.as_str())
        })
        .unwrap_or(0);
    let start = first_hit.saturating_sub(4);
    let mut out = String::new();
    if start > 0 {
        out.push_str("… ");
    }
    for (idx, w) in words[start..].iter().enumerate() {
        if out.chars().count() >= max_chars {
            out.push_str(" …");
            break;
        }
        if idx > 0 {
            out.push(' ');
        }
        let clean: String = w
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect();
        let escaped = escape_html_minimal(w);
        if terms.contains(clean.as_str()) {
            out.push_str("<mark>");
            out.push_str(&escaped);
            out.push_str("</mark>");
        } else {
            out.push_str(&escaped);
        }
    }
    out
}

#[must_use]
pub fn suggest_did_you_mean<'a>(query: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let q = query.to_lowercase();
    let mut best: Option<(&'a str, usize)> = None;

    for &candidate in candidates {
        let c_lower = candidate.to_lowercase();
        let dist = damerau_levenshtein(&q, &c_lower);
        if dist <= 2 {
            if let Some((_, best_dist)) = best {
                if dist < best_dist {
                    best = Some((candidate, dist));
                }
            } else {
                best = Some((candidate, dist));
            }
        }
    }

    best.map(|(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_damerau_levenshtein_distance() {
        assert_eq!(damerau_levenshtein("rust", "rust"), 0);
        assert_eq!(damerau_levenshtein("teh", "the"), 1); // transposition
        assert_eq!(damerau_levenshtein("robert", "rupert"), 2);
    }

    #[test]
    fn test_soundex_phonetic_equivalence() {
        assert_eq!(soundex("Robert"), soundex("Rupert"));
        assert_eq!(soundex("Smith"), soundex("Smythe"));
        assert_eq!(soundex("Jackson"), soundex("Jaxon"));
    }

    #[test]
    fn test_fuzzy_search_and_did_you_mean() {
        let mut index = FuzzySearchIndex::new();
        index.add("doc_1", "Authentication and security architecture for Rust");
        index.add("doc_2", "Database query optimization and postgres pool");

        // Search with typo: "securty" -> "security"
        let hits = index.search("securty", 2, 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].id, "doc_1");
        assert_eq!(hits[0].text, "security");

        // Suggest did you mean
        let suggestion = index.suggest_did_you_mean("optimzation");
        assert_eq!(suggestion.as_deref(), Some("optimization"));
    }

    #[test]
    fn test_bm25_ranking_and_escaped_snippets() {
        let mut index = FuzzySearchIndex::new();
        index.add("a", "rust rust <script>alert(1)</script> async server");
        index.add("b", "general web notes without repetition");
        let hits = index.search_bm25("rust server", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "a");
        assert!(hits[0].score > 0.0);
        assert!(hits[0].snippet.contains("<mark>rust</mark>"));
        assert!(!hits[0].snippet.contains("<script>"));
        assert!(hits[0].snippet.contains("&lt;script&gt;"));
    }
}
