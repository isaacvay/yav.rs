//! High-performance Radix Prefix Tree (Trie) for $O(L)$ route resolution.
//!
//! Provides deterministic logarithmic-time prefix routing matching Next.js / Axum priority:
//! `Static (3) > Dynamic (2) > CatchAll (1)`.

use std::collections::HashMap;

use crate::matcher::{compare_route_priority, parse_query_string};
use crate::route::{Route, RouteMatch, RouteSegment};

/// A node in the Radix Route Trie.
#[derive(Debug, Clone, Default)]
pub struct RouteTrieNode {
    /// Static path children indexed by segment literal (e.g. "about", "posts")
    pub static_children: HashMap<String, RouteTrieNode>,
    /// Dynamic parameter child (e.g. ":id", ":slug") with parameter name and subtree
    pub dynamic_child: Option<(String, Box<RouteTrieNode>)>,
    /// Catch-all terminal child (e.g. "*path") with parameter name and subtree
    pub catch_all_child: Option<(String, Box<RouteTrieNode>)>,
    /// End-of-path routes registered at this node (differentiated by HTTP method)
    pub routes: Vec<Route>,
}

/// High-performance Prefix Route Trie for $O(L)$ route dispatching.
#[derive(Debug, Clone, Default)]
pub struct RouteTrie {
    root: RouteTrieNode,
}

impl RouteTrie {
    /// Create a new, empty route trie.
    #[must_use]
    pub fn new() -> Self {
        Self {
            root: RouteTrieNode::default(),
        }
    }

    /// Insert a route into the prefix trie.
    pub fn insert(&mut self, route: Route) {
        let mut curr = &mut self.root;

        for seg in &route.segments {
            match seg {
                RouteSegment::Static(s) => {
                    curr = curr.static_children.entry(s.clone()).or_default();
                }
                RouteSegment::Dynamic(param) => {
                    let (_, next_node) = curr
                        .dynamic_child
                        .get_or_insert_with(|| (param.clone(), Box::new(RouteTrieNode::default())));
                    curr = next_node;
                }
                RouteSegment::CatchAll(param) => {
                    let (_, next_node) = curr
                        .catch_all_child
                        .get_or_insert_with(|| (param.clone(), Box::new(RouteTrieNode::default())));
                    curr = next_node;
                }
            }
        }

        curr.routes.push(route);
    }

    /// Resolve an incoming HTTP method and URL in a single $O(L)$ trie traversal
    /// without re-splitting paths or calling `match_route`.
    #[must_use]
    pub fn resolve(&self, method: &str, raw_url: &str) -> Option<RouteMatch> {
        let url_without_hash = raw_url.split('#').next().unwrap_or(raw_url);
        let (path_part, query_str) = match url_without_hash.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (url_without_hash, None),
        };
        let req_segments: Vec<&str> = path_part.split('/').filter(|s| !s.is_empty()).collect();

        let best_route = self.match_node(&self.root, &req_segments, 0, method)?;

        // Bind parameter names directly from `best_route.segments` so sibling dynamic
        // routes sharing a trie node (e.g. `/users/:id` and `/users/:user_id/posts/:post_id`)
        // always receive their own declared parameter names.
        let mut params = HashMap::new();
        for (idx, seg) in best_route.segments.iter().enumerate() {
            match seg {
                RouteSegment::Dynamic(name) => {
                    if let Some(raw_seg) = req_segments.get(idx) {
                        params.insert(
                            name.clone(),
                            crate::matcher::percent_decode_path_segment(raw_seg),
                        );
                    }
                }
                RouteSegment::CatchAll(name) => {
                    let rest = req_segments[idx.min(req_segments.len())..]
                        .iter()
                        .map(|s| crate::matcher::percent_decode_path_segment(s))
                        .collect::<Vec<_>>()
                        .join("/");
                    params.insert(name.clone(), rest);
                    break;
                }
                RouteSegment::Static(_) => {}
            }
        }

        let query = query_str.map(parse_query_string).unwrap_or_default();

        Some(RouteMatch::new(best_route.clone(), params, query))
    }

    fn match_node<'a>(
        &'a self,
        node: &'a RouteTrieNode,
        segments: &[&str],
        index: usize,
        method: &str,
    ) -> Option<&'a Route> {
        let mut best: Option<&'a Route> = None;
        let mut consider = |candidate: &'a Route| {
            best = match best {
                Some(current) => {
                    if compare_route_priority(candidate, current).is_gt() {
                        Some(candidate)
                    } else {
                        Some(current)
                    }
                }
                None => Some(candidate),
            };
        };

        // 1. Terminal routes at exact path depth
        if index == segments.len() {
            for r in &node.routes {
                if r.matches_method(method) {
                    consider(r);
                }
            }
        }

        if index < segments.len() {
            let decoded = crate::matcher::percent_decode_path_segment(segments[index]);
            let seg = decoded.as_str();

            // 2. Static branch (highest priority)
            if let Some(static_child) = node.static_children.get(seg) {
                if let Some(r) = self.match_node(static_child, segments, index + 1, method) {
                    consider(r);
                }
            }

            // 3. Dynamic branch (medium priority)
            if let Some((_, ref dynamic_child)) = node.dynamic_child {
                if let Some(r) = self.match_node(dynamic_child, segments, index + 1, method) {
                    consider(r);
                }
            }
        }

        // 4. Catch-all terminal branch
        if let Some((_, ref catch_all_node)) = node.catch_all_child {
            for r in &catch_all_node.routes {
                if r.matches_method(method) {
                    consider(r);
                }
            }
        }

        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_route_trie_static_and_dynamic() {
        let mut trie = RouteTrie::new();
        trie.insert(Route::new("GET", "/", "root"));
        trie.insert(Route::new("GET", "/about", "about"));
        trie.insert(Route::new("GET", "/users/:id", "user_detail"));
        trie.insert(Route::new("GET", "/users/:id/settings", "user_settings"));
        trie.insert(Route::new("GET", "/files/*path", "files"));

        let m1 = trie.resolve("GET", "/").unwrap();
        assert_eq!(m1.route.handler, "root");

        let m2 = trie.resolve("GET", "/about").unwrap();
        assert_eq!(m2.route.handler, "about");

        let m3 = trie.resolve("GET", "/users/42").unwrap();
        assert_eq!(m3.route.handler, "user_detail");
        assert_eq!(m3.params.get("id"), Some(&"42".to_string()));

        let m4 = trie.resolve("GET", "/users/99/settings").unwrap();
        assert_eq!(m4.route.handler, "user_settings");
        assert_eq!(m4.params.get("id"), Some(&"99".to_string()));

        let m5 = trie.resolve("GET", "/files/docs/report.pdf").unwrap();
        assert_eq!(m5.route.handler, "files");
        assert_eq!(m5.params.get("path"), Some(&"docs/report.pdf".to_string()));
    }
}
