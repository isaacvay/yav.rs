//! Lightweight GraphQL schema executor and a self-contained playground page.
//!
//! Provides a minimal but functional GraphQL query and mutation resolution engine
//! with top-level field selection, aliasing, variable substitution, and introspection.
//!
//! ## Capabilities
//! - Top-level and nested query/mutation field resolution with typed resolvers.
//! - Field aliasing (`alias: fieldName`), `$varName` variable substitution, named
//!   `fragment` spreads, `@include`/`@skip` directives, SDL parsing, `DataLoader`,
//!   and subscription channels.
//! - Basic introspection (`__schema { types }`).
//! - A small hand-written HTML playground page (not GraphiQL 3.x, no CDN
//!   bundles, no external JavaScript).
//!
//! ## Limitations
//! This is a lightweight engine designed for simple-to-medium schemas. It does **not**
//! perform full GraphQL specification static type validation or federation planning.
//! For very complex schemas, consider pairing `async-graphql` with your Yav app.

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    response::Response,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc};

/// GraphQL field resolver closure type.
pub type FieldResolver =
    Arc<dyn Fn(HashMap<String, Value>) -> Result<Value, String> + Send + Sync + 'static>;

/// Represents a scalar or compound GraphQL type.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphQlType {
    String,
    Int,
    Float,
    Boolean,
    Id,
    Object(String),
    List(Box<GraphQlType>),
    NonNull(Box<GraphQlType>),
}

/// A field definition in an object type.
#[derive(Clone)]
pub struct GraphQlField {
    pub name: String,
    pub description: Option<String>,
    pub return_type: GraphQlType,
    pub args: HashMap<String, GraphQlType>,
    pub resolver: Option<FieldResolver>,
}

/// A GraphQL object type composed of named fields.
#[derive(Clone, Default)]
pub struct GraphQlObject {
    pub name: String,
    pub fields: HashMap<String, GraphQlField>,
}

impl GraphQlObject {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            fields: HashMap::new(),
        }
    }

    /// Add a field to the object type with a synchronous/async-safe resolver function.
    pub fn field<F>(
        mut self,
        name: impl Into<String>,
        return_type: GraphQlType,
        resolver: F,
    ) -> Self
    where
        F: Fn(HashMap<String, Value>) -> Result<Value, String> + Send + Sync + 'static,
    {
        let n = name.into();
        self.fields.insert(
            n.clone(),
            GraphQlField {
                name: n,
                description: None,
                return_type,
                args: HashMap::new(),
                resolver: Some(Arc::new(resolver)),
            },
        );
        self
    }
}

/// Root GraphQL Schema with query, mutation, and subscription entrypoints.
#[derive(Clone)]
pub struct GraphQlSchema {
    pub query: GraphQlObject,
    pub mutation: Option<GraphQlObject>,
    pub subscriptions: Option<GraphQlSubscriptions>,
}

/// Incoming GraphQL request payload (POST body).
#[derive(Debug, Clone, Deserialize)]
pub struct GraphQlRequest {
    pub query: String,
    pub operation_name: Option<String>,
    pub variables: Option<HashMap<String, Value>>,
}

/// Standard GraphQL response format.
#[derive(Debug, Clone, Serialize)]
pub struct GraphQlResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphQlError {
    pub message: String,
}

impl GraphQlSchema {
    /// Create a new schema with a root `Query` object.
    pub fn new(query: GraphQlObject) -> Self {
        Self {
            query,
            mutation: None,
            subscriptions: None,
        }
    }

    /// Set root `Mutation` object.
    #[must_use]
    pub fn with_mutation(mut self, mutation: GraphQlObject) -> Self {
        self.mutation = Some(mutation);
        self
    }

    /// Execute a GraphQL query string against this schema (supporting nested field projection,
    /// aliases, `$variables`, named `fragment` spreads, `@include`/`@skip` directives, and introspection).
    pub fn execute(
        &self,
        query_str: &str,
        variables: Option<&HashMap<String, Value>>,
    ) -> GraphQlResponse {
        let trimmed = query_str.trim();

        // 1. Introspection query shortcut for tooling like Apollo / GraphiQL
        if trimmed.contains("__schema") {
            return GraphQlResponse {
                data: Some(json!({
                    "__schema": {
                        "queryType": { "name": self.query.name },
                        "mutationType": self.mutation.as_ref().map(|m| json!({ "name": m.name })),
                        "types": self.introspect_types(),
                    }
                })),
                errors: None,
            };
        }

        // Extract top-level `fragment Name on Type { ... }` blocks
        let mut fragments: HashMap<String, String> = HashMap::new();
        let mut op_query = String::new();
        let mut rest = trimmed;
        while let Some(frag_pos) = rest.find("fragment ") {
            op_query.push_str(&rest[..frag_pos]);
            let after_kw = rest[frag_pos + "fragment ".len()..].trim_start();
            if let Some(brace_open) = after_kw.find('{') {
                let header = after_kw[..brace_open].trim();
                let frag_name = header.split_whitespace().next().unwrap_or("").to_string();
                let mut depth = 0usize;
                let mut end_brace = None;
                for (i, ch) in after_kw[brace_open..].char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end_brace = Some(brace_open + i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(end_idx) = end_brace {
                    if !frag_name.is_empty() {
                        fragments.insert(
                            frag_name,
                            after_kw[brace_open + 1..end_idx].trim().to_string(),
                        );
                    }
                    rest = &after_kw[end_idx + 1..];
                    continue;
                }
            }
            op_query.push_str(&rest[frag_pos..]);
            rest = "";
            break;
        }
        op_query.push_str(rest);
        let op_trimmed = op_query.trim();

        // 2. Determine operation type: query or mutation
        let is_mutation = op_trimmed.starts_with("mutation");
        let target_object = if is_mutation {
            match &self.mutation {
                Some(m) => m,
                None => {
                    return GraphQlResponse {
                        data: None,
                        errors: Some(vec![GraphQlError {
                            message: "Mutations are not supported on this schema".to_string(),
                        }]),
                    };
                }
            }
        } else {
            &self.query
        };

        // 3. Extract top-level operation body `{ ... }` and expand fragments
        let body_str = if let Some(open_brace) = op_trimmed.find('{') {
            if let Some(close_brace) = op_trimmed.rfind('}') {
                &op_trimmed[open_brace + 1..close_brace]
            } else {
                op_trimmed
            }
        } else {
            op_trimmed
        };
        let expanded_body = match expand_fragments_checked(body_str, &fragments) {
            Ok(s) => s,
            Err(msg) => {
                return GraphQlResponse {
                    data: None,
                    errors: Some(vec![GraphQlError { message: msg }]),
                };
            }
        };

        let mut data_map = serde_json::Map::new();
        let mut errors = Vec::new();
        const MAX_TOP_LEVEL_FIELDS: usize = 64;

        let top_fields = split_top_level_fields(&expanded_body);
        if top_fields.len() > MAX_TOP_LEVEL_FIELDS {
            return GraphQlResponse {
                data: None,
                errors: Some(vec![GraphQlError {
                    message: format!("Query exceeds maximum field count ({MAX_TOP_LEVEL_FIELDS})"),
                }]),
            };
        }

        for line in top_fields {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if !should_include_field(line, variables) {
                continue;
            }

            // Extract field alias, field name, arguments and optional nested `{ ... }` selection
            let (output_key, field_name, mut args, nested_body) = parse_field_full(line);

            // Substitute variable references if provided ($var_name)
            if let Some(vars) = variables {
                for val in args.values_mut() {
                    if let Some(s) = val.as_str() {
                        if let Some(var_name) = s.strip_prefix('$') {
                            if let Some(resolved) = vars.get(var_name) {
                                *val = resolved.clone();
                            }
                        }
                    }
                }
            }

            if let Some(field) = target_object.fields.get(&field_name) {
                if let Some(resolver) = &field.resolver {
                    match resolver(args) {
                        Ok(val) => {
                            let projected = if let Some(nb) = nested_body {
                                project_selection_set(val, nb, variables, &fragments, 0)
                            } else {
                                val
                            };
                            data_map.insert(output_key, projected);
                        }
                        Err(err) => {
                            errors.push(GraphQlError { message: err });
                        }
                    }
                } else {
                    data_map.insert(output_key, Value::Null);
                }
            } else {
                errors.push(GraphQlError {
                    message: format!(
                        "Unknown field '{field_name}' on type '{}'",
                        target_object.name
                    ),
                });
            }
        }

        GraphQlResponse {
            data: if data_map.is_empty() && !errors.is_empty() {
                None
            } else {
                Some(Value::Object(data_map))
            },
            errors: if errors.is_empty() {
                None
            } else {
                Some(errors)
            },
        }
    }

    fn introspect_types(&self) -> Vec<Value> {
        let mut types = vec![json!({
            "name": self.query.name,
            "kind": "OBJECT",
            "fields": self.query.fields.keys().map(|k| json!({ "name": k })).collect::<Vec<_>>(),
        })];
        if let Some(m) = &self.mutation {
            types.push(json!({
                "name": m.name,
                "kind": "OBJECT",
                "fields": m.fields.keys().map(|k| json!({ "name": k })).collect::<Vec<_>>(),
            }));
        }
        types
    }
}

fn split_top_level_fields(body: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut brace_depth = 0;
    let mut paren_depth = 0;
    let mut in_quote = false;
    let mut quote_char = '"';

    for (idx, ch) in body.char_indices() {
        if in_quote {
            current.push(ch);
            if ch == quote_char {
                in_quote = false;
            }
            continue;
        }

        match ch {
            '"' | '\'' => {
                in_quote = true;
                quote_char = ch;
                current.push(ch);
            }
            '{' => {
                brace_depth += 1;
                current.push(ch);
            }
            '}' => {
                if brace_depth > 0 {
                    brace_depth -= 1;
                }
                current.push(ch);
                if brace_depth == 0 && paren_depth == 0 {
                    let trimmed = current.trim();
                    if !trimmed.is_empty() {
                        fields.push(trimmed.to_string());
                    }
                    current.clear();
                }
            }
            '(' => {
                paren_depth += 1;
                current.push(ch);
            }
            ')' => {
                if paren_depth > 0 {
                    paren_depth -= 1;
                }
                current.push(ch);
            }
            '\n' | '\r' | ';' | ',' if brace_depth == 0 && paren_depth == 0 => {
                let trimmed = current.trim();
                if !trimmed.is_empty() {
                    fields.push(trimmed.to_string());
                }
                current.clear();
            }
            ' ' | '\t' if brace_depth == 0 && paren_depth == 0 => {
                let trimmed = current.trim();
                let next_non_ws = body[idx + ch.len_utf8()..].trim_start().chars().next();
                if !trimmed.is_empty()
                    && !trimmed.ends_with(':')
                    && !matches!(next_non_ws, Some('(' | '{' | ':' | '@'))
                {
                    fields.push(trimmed.to_string());
                    current.clear();
                } else {
                    current.push(ch);
                }
            }
            _ => {
                current.push(ch);
            }
        }
    }

    let trimmed = current.trim();
    if !trimmed.is_empty() {
        fields.push(trimmed.to_string());
    }

    fields
}

fn split_top_level_args(args_str: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut depth = 0usize;

    for (i, &b) in args_str.as_bytes().iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let s = args_str[start..i].trim();
                if !s.is_empty() {
                    parts.push(s);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = args_str[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

const MAX_FRAGMENT_DEPTH: usize = 16;
const MAX_FRAGMENT_EXPANSIONS: usize = 64;
const MAX_SELECTION_DEPTH: usize = 12;

fn expand_fragments_checked(
    body: &str,
    fragments: &HashMap<String, String>,
) -> Result<String, String> {
    let mut visited = std::collections::HashSet::new();
    let mut expansions = 0usize;
    expand_fragments_inner(body, fragments, &mut visited, 0, &mut expansions)
}

fn expand_fragments_inner(
    body: &str,
    fragments: &HashMap<String, String>,
    stack: &mut std::collections::HashSet<String>,
    depth: usize,
    expansions: &mut usize,
) -> Result<String, String> {
    if depth > MAX_FRAGMENT_DEPTH {
        return Err(format!(
            "Fragment nesting exceeds maximum depth ({MAX_FRAGMENT_DEPTH})"
        ));
    }
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    let bytes = body.as_bytes();
    while i < bytes.len() {
        if body[i..].starts_with("...") {
            let after = &body[i + 3..];
            let trimmed = after.trim_start();
            // Skip inline fragment syntax if not named
            if !trimmed.starts_with("on ") && !trimmed.starts_with('{') {
                let name_len = trimmed
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(trimmed.len());
                if name_len > 0 {
                    let frag_name = &trimmed[..name_len];
                    if let Some(frag_body) = fragments.get(frag_name) {
                        *expansions += 1;
                        if *expansions > MAX_FRAGMENT_EXPANSIONS {
                            return Err(format!(
                                "Fragment expansion limit exceeded ({MAX_FRAGMENT_EXPANSIONS})"
                            ));
                        }
                        if !stack.insert(frag_name.to_string()) {
                            return Err(format!(
                                "Circular fragment spread detected: '{frag_name}'"
                            ));
                        }
                        let expanded = expand_fragments_inner(
                            frag_body,
                            fragments,
                            stack,
                            depth + 1,
                            expansions,
                        )?;
                        stack.remove(frag_name);
                        out.push_str(&expanded);
                        let consumed = (after.len() - trimmed.len()) + name_len;
                        i += 3 + consumed;
                        continue;
                    }
                }
            }
        }
        let Some(ch) = body[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    Ok(out)
}

fn expand_fragments(body: &str, fragments: &HashMap<String, String>) -> String {
    expand_fragments_checked(body, fragments).unwrap_or_default()
}

fn project_selection_set(
    val: Value,
    selection_body: &str,
    variables: Option<&HashMap<String, Value>>,
    fragments: &HashMap<String, String>,
    depth: usize,
) -> Value {
    if depth >= MAX_SELECTION_DEPTH {
        return Value::Null;
    }
    match val {
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| {
                    project_selection_set(item, selection_body, variables, fragments, depth + 1)
                })
                .collect(),
        ),
        Value::Object(obj) => {
            let expanded = expand_fragments(selection_body, fragments);
            let mut projected = serde_json::Map::new();
            for sub in split_top_level_fields(&expanded) {
                let sub = sub.trim();
                if sub.is_empty() || sub.starts_with('#') {
                    continue;
                }
                if !should_include_field(sub, variables) {
                    continue;
                }
                let (out_key, target_field, _, nested_body) = parse_field_full(sub);
                if let Some(child_val) = obj.get(&target_field).cloned() {
                    let final_val = if let Some(nb) = nested_body {
                        project_selection_set(child_val, nb, variables, fragments, depth + 1)
                    } else {
                        child_val
                    };
                    projected.insert(out_key, final_val);
                }
            }
            Value::Object(projected)
        }
        other => other,
    }
}

fn should_include_field(line: &str, variables: Option<&HashMap<String, Value>>) -> bool {
    let header = line.split('{').next().unwrap_or(line);
    if let Some(pos) = header.find("@include(") {
        if let Some(end) = header[pos + 9..].find(')') {
            let expr = header[pos + 9..pos + 9 + end].trim();
            if let Some(val_str) = expr.strip_prefix("if:").map(str::trim) {
                return resolve_bool_directive(val_str, variables, true);
            }
        }
    }
    if let Some(pos) = header.find("@skip(") {
        if let Some(end) = header[pos + 6..].find(')') {
            let expr = header[pos + 6..pos + 6 + end].trim();
            if let Some(val_str) = expr.strip_prefix("if:").map(str::trim) {
                return !resolve_bool_directive(val_str, variables, false);
            }
        }
    }
    true
}

fn resolve_bool_directive(
    token: &str,
    variables: Option<&HashMap<String, Value>>,
    default: bool,
) -> bool {
    if let Some(var_name) = token.strip_prefix('$') {
        return variables
            .and_then(|v| v.get(var_name))
            .and_then(|v| v.as_bool())
            .unwrap_or(default);
    }
    match token {
        "true" => true,
        "false" => false,
        _ => default,
    }
}

fn parse_field_full(line: &str) -> (String, String, HashMap<String, Value>, Option<&str>) {
    let nested_body = line.find('{').and_then(|open| {
        line.rfind('}')
            .filter(|&close| close > open)
            .map(|close| &line[open + 1..close])
    });
    let (out_key, field, args) = parse_field_and_args(line);
    (out_key, field, args, nested_body)
}

fn parse_field_and_args(line: &str) -> (String, String, HashMap<String, Value>) {
    let mut args = HashMap::new();
    let before_brace = if let Some(brace_idx) = line.find('{') {
        &line[..brace_idx]
    } else {
        line
    };
    // Strip trailing directives (`@include(...)`, `@skip(...)`) before parsing field/args
    let without_directives = if let Some(at_idx) = before_brace.find('@') {
        before_brace[..at_idx].trim()
    } else {
        before_brace.trim()
    };

    let (raw_field, raw_args) = if let Some(paren_start) = without_directives.find('(') {
        let field_part = without_directives[..paren_start].trim();
        let args_part = if let Some(paren_end) = without_directives.rfind(')') {
            &without_directives[paren_start + 1..paren_end]
        } else {
            ""
        };
        (field_part, Some(args_part))
    } else {
        let field_part = without_directives
            .split_whitespace()
            .next()
            .unwrap_or(without_directives);
        (field_part, None)
    };

    // Check alias: e.g. "u1: user" or "user"
    let (output_key, target_field) = if let Some((alias, field)) = raw_field.split_once(':') {
        (alias.trim().to_string(), field.trim().to_string())
    } else {
        (raw_field.to_string(), raw_field.to_string())
    };

    if let Some(inner_args) = raw_args {
        for pair in split_top_level_args(inner_args) {
            if let Some((k, v)) = pair.split_once(':') {
                let k = k.trim().to_string();
                let v_trimmed = v.trim();
                let is_quoted = (v_trimmed.starts_with('"') && v_trimmed.ends_with('"'))
                    || (v_trimmed.starts_with('\'') && v_trimmed.ends_with('\''));
                let v_str = if is_quoted && v_trimmed.len() >= 2 {
                    &v_trimmed[1..v_trimmed.len() - 1]
                } else {
                    v_trimmed
                };
                if is_quoted {
                    args.insert(k, json!(v_str));
                } else if let Ok(num) = v_str.parse::<i64>() {
                    args.insert(k, json!(num));
                } else if let Ok(num) = v_str.parse::<f64>() {
                    args.insert(k, json!(num));
                } else if v_str == "true" || v_str == "false" {
                    args.insert(k, json!(v_str == "true"));
                } else if v_str == "null" {
                    args.insert(k, Value::Null);
                } else {
                    args.insert(k, json!(v_str));
                }
            }
        }
    }

    (output_key, target_field, args)
}

/// Self-contained playground page for the given GraphQL endpoint.
///
/// This is a small hand-written HTML page, not the GraphiQL 3.x IDE. The
/// endpoint is serialised as a JS/JSON string literal (with `<`, `>`, `&`,
/// `/` and U+2028/U+2029 escaped), so a caller-controlled endpoint cannot
/// break out of the inline `<script>` element.
pub fn graphiql_html(endpoint: &str) -> String {
    let endpoint_js = crate::streaming::escape_js_string_literal(endpoint);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>Yav GraphiQL Explorer</title>
  <style>
    body {{ margin: 0; background: #0f172a; color: #f8fafc; font-family: ui-monospace, monospace; display: flex; flex-direction: column; height: 100vh; }}
    header {{ background: #1e293b; padding: 12px 24px; border-bottom: 1px solid #334155; display: flex; justify-content: space-between; align-items: center; }}
    .main {{ display: flex; flex: 1; }}
    textarea {{ flex: 1; background: #020617; color: #38bdf8; border: none; padding: 20px; font-family: monospace; font-size: 14px; outline: none; resize: none; }}
    .response {{ flex: 1; background: #090d16; color: #a7f3d0; border-left: 1px solid #334155; padding: 20px; overflow: auto; white-space: pre-wrap; }}
    button {{ background: #6366f1; color: white; border: none; padding: 8px 18px; border-radius: 6px; font-weight: bold; cursor: pointer; }}
    button:hover {{ background: #4f46e5; }}
  </style>
</head>
<body>
  <header>
    <div style="font-weight: bold; font-size: 16px;">🦀 Yav.rs GraphQL Playground</div>
    <button id="run-btn">▶ Execute Query</button>
  </header>
  <div class="main">
    <textarea id="query" spellcheck="false">{{
  hello
  serverTime
}}</textarea>
    <div id="output" class="response">// Execute query to inspect JSON response</div>
  </div>
  <script>
    async function runQuery() {{
      var q = document.getElementById('query').value;
      var out = document.getElementById('output');
      out.textContent = 'Executing...';
      try {{
        var hdrs = {{ 'Content-Type': 'application/json' }};
        var csrfMeta = document.querySelector('meta[name="csrf-token"]');
        if (csrfMeta && csrfMeta.content) hdrs['X-CSRF-Token'] = csrfMeta.content;
        var res = await fetch({endpoint_js}, {{
          method: 'POST',
          headers: hdrs,
          body: JSON.stringify({{ query: q }})
        }});
        if (!res.ok) {{
          out.textContent = 'HTTP Error ' + res.status;
          return;
        }}
        var json = await res.json();
        out.textContent = JSON.stringify(json, null, 2);
      }} catch(err) {{
        out.textContent = 'Error: ' + err.message;
      }}
    }}
    document.getElementById('run-btn').addEventListener('click', runQuery);
  </script>
</body>
</html>"#
    )
}

/// Unified Axum handler for `GET /graphql` (Playground/Schema) and `POST /graphql` (Execution).
pub async fn graphql_handler(schema: Arc<GraphQlSchema>, req: Request<Body>) -> Response {
    graphql_handler_at(schema, "/graphql", req).await
}

/// Unified Axum handler mounted at a custom `endpoint` path.
pub async fn graphql_handler_at(
    schema: Arc<GraphQlSchema>,
    endpoint: &str,
    req: Request<Body>,
) -> Response {
    if req.method() == axum::http::Method::GET {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .body(Body::from(graphiql_html(endpoint)))
            .unwrap_or_else(|_| Response::new(Body::empty()));
    }

    let bytes = match axum::body::to_bytes(req.into_body(), 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => {
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"errors":[{"message":"Invalid request body"}]}"#,
                ))
                .unwrap_or_else(|_| Response::new(Body::empty()));
        }
    };

    let payload: GraphQlRequest = match serde_json::from_slice(&bytes) {
        Ok(p) => p,
        Err(_) => {
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"errors":[{"message":"Malformed JSON GraphQL payload"}]}"#,
                ))
                .unwrap_or_else(|_| Response::new(Body::empty()));
        }
    };

    if payload.query.trim_start().starts_with("subscription") {
        return match schema.subscribe(&payload.query, payload.variables.as_ref()) {
            Ok(sub) => {
                let (tx, stream) = crate::sse::sse_channel(32);
                let vars = payload.variables;
                tokio::spawn(async move {
                    let mut rx = sub.receiver;
                    let mut seq = 0u64;
                    loop {
                        let val = tokio::select! {
                            _ = tx.closed() => break,
                            maybe = rx.recv() => match maybe {
                                Some(v) => v,
                                None => break,
                            }
                        };
                        let projected = if let Some(ref nb) = sub.selection_body {
                            project_selection_set(val, nb, vars.as_ref(), &sub.fragments, 0)
                        } else {
                            val
                        };
                        let mut data = serde_json::Map::new();
                        data.insert(sub.output_key.clone(), projected);
                        let resp = GraphQlResponse {
                            data: Some(Value::Object(data)),
                            errors: None,
                        };
                        let payload_json = serde_json::to_string(&resp).unwrap_or_default();
                        seq += 1;
                        if tx
                            .send(
                                crate::sse::SseMsg::new(payload_json)
                                    .event("next")
                                    .id(seq.to_string()),
                            )
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    let _ = tx
                        .send(crate::sse::SseMsg::new("complete").event("complete"))
                        .await;
                });
                crate::sse::sse_response(stream)
            }
            Err(errors) => {
                let err_resp = GraphQlResponse {
                    data: None,
                    errors: Some(errors),
                };
                let body = serde_json::to_string(&err_resp).unwrap_or_default();
                Response::builder()
                    .status(StatusCode::BAD_REQUEST)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body))
                    .unwrap_or_else(|_| Response::new(Body::empty()))
            }
        };
    }

    let res = schema.execute(&payload.query, payload.variables.as_ref());
    let res_json = serde_json::to_string(&res).unwrap_or_default();

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(res_json))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

// ---------------------------------------------------------------------------
//  Subscriptions — GraphQL over WebSocket (simplified graphql-ws protocol)
// ---------------------------------------------------------------------------

/// A subscription resolver returns a channel receiver that emits events.
pub type SubscriptionResolver =
    Arc<dyn Fn(HashMap<String, Value>) -> tokio::sync::mpsc::Receiver<Value> + Send + Sync>;

/// Subscription field definition.
#[derive(Clone)]
pub struct GraphQlSubscription {
    pub name: String,
    pub description: Option<String>,
    pub return_type: GraphQlType,
    pub resolver: SubscriptionResolver,
}

/// Subscription registry.
#[derive(Clone, Default)]
pub struct GraphQlSubscriptions {
    pub fields: HashMap<String, GraphQlSubscription>,
}

impl GraphQlSubscriptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a subscription field.
    pub fn field<F>(
        mut self,
        name: impl Into<String>,
        return_type: GraphQlType,
        resolver: F,
    ) -> Self
    where
        F: Fn(HashMap<String, Value>) -> tokio::sync::mpsc::Receiver<Value> + Send + Sync + 'static,
    {
        let n = name.into();
        self.fields.insert(
            n.clone(),
            GraphQlSubscription {
                name: n,
                description: None,
                return_type,
                resolver: Arc::new(resolver),
            },
        );
        self
    }
}

/// Active GraphQL subscription stream handle returned by [`GraphQlSchema::subscribe`].
pub struct GraphQlSubscriptionStream {
    pub output_key: String,
    pub selection_body: Option<String>,
    pub fragments: HashMap<String, String>,
    pub receiver: tokio::sync::mpsc::Receiver<Value>,
}

impl GraphQlSchema {
    /// Set root subscription object.
    #[must_use]
    pub fn with_subscriptions(mut self, subs: GraphQlSubscriptions) -> Self {
        self.subscriptions = Some(subs);
        self
    }

    /// Resolve a GraphQL `subscription { field(...) { ... } }` operation into a live event stream.
    pub fn subscribe(
        &self,
        query: &str,
        variables: Option<&HashMap<String, Value>>,
    ) -> Result<GraphQlSubscriptionStream, Vec<GraphQlError>> {
        let subs = self.subscriptions.as_ref().ok_or_else(|| {
            vec![GraphQlError {
                message: "Subscriptions are not enabled on this schema".to_string(),
            }]
        })?;

        let trimmed = query.trim();
        let mut fragments = HashMap::new();
        let mut op_query = String::new();
        let mut rest = trimmed;
        while let Some(frag_pos) = rest.find("fragment ") {
            op_query.push_str(&rest[..frag_pos]);
            let after_kw = &rest[frag_pos + "fragment ".len()..];
            if let Some(brace_open) = after_kw.find('{') {
                let header = &after_kw[..brace_open];
                let frag_name = header.split_whitespace().next().unwrap_or("").to_string();
                let mut depth = 0usize;
                let mut end_brace = None;
                for (i, ch) in after_kw[brace_open..].char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end_brace = Some(brace_open + i);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(end_idx) = end_brace {
                    if !frag_name.is_empty() {
                        fragments.insert(
                            frag_name,
                            after_kw[brace_open + 1..end_idx].trim().to_string(),
                        );
                    }
                    rest = &after_kw[end_idx + 1..];
                    continue;
                }
            }
            op_query.push_str(&rest[frag_pos..]);
            rest = "";
            break;
        }
        op_query.push_str(rest);
        let op_trimmed = op_query.trim();

        let body_str = if let Some(open_brace) = op_trimmed.find('{') {
            if let Some(close_brace) = op_trimmed.rfind('}') {
                &op_trimmed[open_brace + 1..close_brace]
            } else {
                op_trimmed
            }
        } else {
            op_trimmed
        };
        let expanded_body = expand_fragments_checked(body_str, &fragments)
            .map_err(|msg| vec![GraphQlError { message: msg }])?;

        let fields = split_top_level_fields(&expanded_body);
        let first_field = fields
            .iter()
            .map(|s| s.trim())
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .ok_or_else(|| {
                vec![GraphQlError {
                    message: "Subscription query must select a subscription field".to_string(),
                }]
            })?;

        let (output_key, field_name, mut args, nested_body) = parse_field_full(first_field);
        if let Some(vars) = variables {
            for val in args.values_mut() {
                if let Some(s) = val.as_str() {
                    if let Some(var_name) = s.strip_prefix('$') {
                        if let Some(resolved) = vars.get(var_name) {
                            *val = resolved.clone();
                        }
                    }
                }
            }
        }

        let field = subs.fields.get(&field_name).ok_or_else(|| {
            vec![GraphQlError {
                message: format!("Unknown subscription field '{field_name}'"),
            }]
        })?;

        let rx = (field.resolver)(args);
        Ok(GraphQlSubscriptionStream {
            output_key,
            selection_body: nested_body.map(str::to_string),
            fragments,
            receiver: rx,
        })
    }
}

// ---------------------------------------------------------------------------
//  DataLoader — batching N+1 prevention pattern
// ---------------------------------------------------------------------------

type PendingBatch<K, V> = Vec<(K, tokio::sync::oneshot::Sender<Option<V>>)>;

/// A generic DataLoader that batches individual load requests within a time
/// window, then calls a batch function once. The result is a `HashMap` keyed
/// by the requested keys.
///
/// # Example
/// ```rust,ignore
/// let loader = DataLoader::new(|keys: Vec<i64>| async move {
///     // Single DB query for all keys
///     db.query("SELECT * FROM users WHERE id = ANY($1)", &[&keys]).await
///         .into_iter()
///         .map(|u| (u.id, u))
///         .collect()
/// });
/// let user = loader.load(42).await;
/// ```
pub struct DataLoader<K, V, F>
where
    K: std::hash::Hash + Eq + Clone + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    F: Fn(Vec<K>) -> std::pin::Pin<Box<dyn std::future::Future<Output = HashMap<K, V>> + Send>>
        + Send
        + Sync
        + 'static,
{
    batch_fn: Arc<F>,
    cache: Arc<tokio::sync::RwLock<HashMap<K, V>>>,
    pending: Arc<tokio::sync::Mutex<PendingBatch<K, V>>>,
    _marker: std::marker::PhantomData<(K, V)>,
}

impl<K, V, F> DataLoader<K, V, F>
where
    K: std::hash::Hash + Eq + Clone + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
    F: Fn(Vec<K>) -> std::pin::Pin<Box<dyn std::future::Future<Output = HashMap<K, V>> + Send>>
        + Send
        + Sync
        + 'static,
{
    /// Create a new DataLoader with the given batch function.
    pub fn new(batch_fn: F) -> Self {
        Self {
            batch_fn: Arc::new(batch_fn),
            cache: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            pending: Arc::new(tokio::sync::Mutex::new(Vec::new())),
            _marker: std::marker::PhantomData,
        }
    }

    /// Load a single key. If the key is cached, returns immediately.
    /// Otherwise, enqueues it for the next batch.
    pub async fn load(&self, key: K) -> Option<V> {
        // Check cache first
        {
            let cache = self.cache.read().await;
            if let Some(v) = cache.get(&key) {
                return Some(v.clone());
            }
        }

        let (tx, rx) = tokio::sync::oneshot::channel();
        let should_dispatch;
        {
            let mut pending = self.pending.lock().await;
            pending.push((key.clone(), tx));
            should_dispatch = pending.len() == 1;
        }

        if should_dispatch {
            let pending = Arc::clone(&self.pending);
            let batch_fn = Arc::clone(&self.batch_fn);
            let cache = Arc::clone(&self.cache);
            tokio::spawn(async move {
                // Small delay to allow batching
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                let items: PendingBatch<K, V>;
                {
                    let mut p = pending.lock().await;
                    items = std::mem::take(&mut *p);
                }
                let keys: Vec<K> = items.iter().map(|(k, _)| k.clone()).collect();
                let results = (batch_fn)(keys).await;

                // Update cache
                {
                    let mut c = cache.write().await;
                    for (k, v) in &results {
                        c.insert(k.clone(), v.clone());
                    }
                }

                for (k, sender) in items {
                    let _ = sender.send(results.get(&k).cloned());
                }
            });
        }

        rx.await.ok().flatten()
    }

    /// Load multiple keys at once.
    pub async fn load_many(&self, keys: Vec<K>) -> HashMap<K, V> {
        let mut results = HashMap::new();
        let mut uncached = Vec::new();

        {
            let cache = self.cache.read().await;
            for key in &keys {
                if let Some(v) = cache.get(key) {
                    results.insert(key.clone(), v.clone());
                } else {
                    uncached.push(key.clone());
                }
            }
        }

        if !uncached.is_empty() {
            let batch_results = (self.batch_fn)(uncached).await;
            {
                let mut cache = self.cache.write().await;
                for (k, v) in &batch_results {
                    cache.insert(k.clone(), v.clone());
                }
            }
            results.extend(batch_results);
        }

        results
    }

    /// Clear the cache.
    pub async fn clear(&self) {
        self.cache.write().await.clear();
    }
}

// ---------------------------------------------------------------------------
//  SDL Schema-first — parse a .graphql file and generate a skeleton schema
// ---------------------------------------------------------------------------

/// A parsed SDL type definition.
#[derive(Debug, Clone)]
pub struct SdlTypeDef {
    pub name: String,
    pub fields: Vec<SdlFieldDef>,
}

/// A parsed SDL field definition.
#[derive(Debug, Clone)]
pub struct SdlFieldDef {
    pub name: String,
    pub return_type: String,
    pub args: Vec<(String, String)>,
}

/// Parse a minimal SDL schema string into type definitions.
///
/// Supports `type Query { ... }`, `type Mutation { ... }`, and custom types.
/// Returns a list of type definitions that can be used to build a `GraphQlSchema`.
///
/// # Example
/// ```rust,ignore
/// let sdl = r#"
///     type Query {
///         hello: String
///         user(id: ID!): User
///     }
///     type User {
///         id: ID!
///         name: String
///         email: String
///     }
/// "#;
/// let types = parse_sdl(sdl);
/// ```
pub fn parse_sdl(sdl: &str) -> Vec<SdlTypeDef> {
    let mut types = Vec::new();
    let mut chars = sdl.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() || ch == '#' {
            if ch == '#' {
                // Skip comment line
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }

        // Look for 'type' keyword
        let word: String = chars
            .by_ref()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();

        if word != "type" {
            continue;
        }

        // Skip whitespace
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }

        // Type name
        let type_name: String = chars
            .by_ref()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();

        // Skip to opening brace
        while chars.peek().is_some_and(|c| *c != '{') {
            chars.next();
        }
        chars.next(); // consume '{'

        let mut fields = Vec::new();
        let mut depth = 1usize;
        let mut field_buf = String::new();

        for c in chars.by_ref() {
            match c {
                '{' => {
                    depth += 1;
                    field_buf.push(c);
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        // Process last field
                        if let Some(f) = parse_sdl_field(field_buf.trim()) {
                            fields.push(f);
                        }
                        break;
                    }
                    field_buf.push(c);
                }
                '\n' => {
                    let trimmed = field_buf.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('#') {
                        if let Some(f) = parse_sdl_field(trimmed) {
                            fields.push(f);
                        }
                    }
                    field_buf.clear();
                }
                _ => field_buf.push(c),
            }
        }

        if !type_name.is_empty() {
            types.push(SdlTypeDef {
                name: type_name,
                fields,
            });
        }
    }

    types
}

fn parse_sdl_field(line: &str) -> Option<SdlFieldDef> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }

    let (name_and_args, return_type) = line.split_once(':')?;
    let return_type = return_type.trim().to_string();

    let (name, args) = if let Some(paren_start) = name_and_args.find('(') {
        let name = name_and_args[..paren_start].trim().to_string();
        let args_str = name_and_args[paren_start + 1..]
            .trim_end_matches(')')
            .trim();
        let args: Vec<(String, String)> = args_str
            .split(',')
            .filter_map(|a| {
                let a = a.trim();
                let (aname, atype) = a.split_once(':')?;
                Some((aname.trim().to_string(), atype.trim().to_string()))
            })
            .collect();
        (name, args)
    } else {
        (name_and_args.trim().to_string(), Vec::new())
    };

    Some(SdlFieldDef {
        name,
        return_type,
        args,
    })
}

/// Convert an SDL type string to a `GraphQlType`.
pub fn sdl_type_to_graphql(s: &str) -> GraphQlType {
    let s = s.trim();
    if let Some(inner) = s.strip_suffix('!') {
        GraphQlType::NonNull(Box::new(sdl_type_to_graphql(inner)))
    } else if s.starts_with('[') && s.ends_with(']') {
        GraphQlType::List(Box::new(sdl_type_to_graphql(&s[1..s.len() - 1])))
    } else {
        match s {
            "String" => GraphQlType::String,
            "Int" => GraphQlType::Int,
            "Float" => GraphQlType::Float,
            "Boolean" => GraphQlType::Boolean,
            "ID" => GraphQlType::Id,
            other => GraphQlType::Object(other.to_string()),
        }
    }
}

/// Build a `GraphQlSchema` from parsed SDL type definitions.
///
/// Fields will have no resolvers — the caller must attach resolvers
/// after building the skeleton schema.
pub fn schema_from_sdl(types: &[SdlTypeDef]) -> GraphQlSchema {
    let mut query_obj = GraphQlObject::new("Query");
    let mut mutation_obj = None;

    for typedef in types {
        match typedef.name.as_str() {
            "Query" => {
                for field in &typedef.fields {
                    let rt = sdl_type_to_graphql(&field.return_type);
                    let n = field.name.clone();
                    query_obj.fields.insert(
                        n.clone(),
                        GraphQlField {
                            name: n,
                            description: None,
                            return_type: rt,
                            args: field
                                .args
                                .iter()
                                .map(|(k, v)| (k.clone(), sdl_type_to_graphql(v)))
                                .collect(),
                            resolver: None,
                        },
                    );
                }
            }
            "Mutation" => {
                let mut m = GraphQlObject::new("Mutation");
                for field in &typedef.fields {
                    let rt = sdl_type_to_graphql(&field.return_type);
                    let n = field.name.clone();
                    m.fields.insert(
                        n.clone(),
                        GraphQlField {
                            name: n,
                            description: None,
                            return_type: rt,
                            args: field
                                .args
                                .iter()
                                .map(|(k, v)| (k.clone(), sdl_type_to_graphql(v)))
                                .collect(),
                            resolver: None,
                        },
                    );
                }
                mutation_obj = Some(m);
            }
            _ => {
                // Custom types — stored for introspection but not directly
                // added to query/mutation roots
            }
        }
    }

    let mut schema = GraphQlSchema::new(query_obj);
    if let Some(m) = mutation_obj {
        schema = schema.with_mutation(m);
    }
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_graphql_query_execution() {
        let query = GraphQlObject::new("Query")
            .field("hello", GraphQlType::String, |_| Ok(json!("world")))
            .field("user", GraphQlType::Object("User".to_string()), |args| {
                let id = args.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                Ok(json!({ "id": id, "name": "Alice" }))
            });

        let schema = GraphQlSchema::new(query);
        let mut vars = HashMap::new();
        vars.insert("uid".to_string(), json!(99));
        let res = schema.execute(
            "{\n  hello\n  user(id: 42)\n  u_alias: user(id: $uid)\n}",
            Some(&vars),
        );

        assert!(res.errors.is_none());
        let data = res.data.expect("Should have data");
        assert_eq!(data["hello"], "world");
        assert_eq!(data["user"]["id"], 42);
        assert_eq!(data["user"]["name"], "Alice");
        assert_eq!(data["u_alias"]["id"], 99);
    }

    #[test]
    fn test_graphql_introspection() {
        let query =
            GraphQlObject::new("Query").field("ping", GraphQlType::String, |_| Ok(json!("pong")));
        let schema = GraphQlSchema::new(query);
        let res = schema.execute("{ __schema { types } }", None);
        assert!(res.errors.is_none());
        let data = res.data.unwrap();
        assert!(data.to_string().contains("Query"));
    }

    #[test]
    fn test_playground_escapes_endpoint_against_script_breakout() {
        let html = graphiql_html("/graphql");
        assert!(html.contains("fetch(\"\\/graphql\""));
        assert!(!html.contains("cdn."));
        assert!(!html.contains("<script src="));

        let hostile = "</script><script>alert(1)</script>'; fetch('https://evil.example/?";
        let html = graphiql_html(hostile);
        assert!(!html.contains("</script><script>alert(1)"));
        assert!(!html.contains("<script>alert(1)"));
        // The whole endpoint is a single JSON string literal, so the injected
        // quotes and tags are inert data rather than executable JavaScript.
        assert!(html.contains("\\u003c\\/script\\u003e"));
        assert_eq!(html.matches("<script>").count(), 1);
    }

    #[tokio::test]
    async fn test_graphql_subscription_sse_stream() {
        let query =
            GraphQlObject::new("Query").field("ok", GraphQlType::Boolean, |_| Ok(json!(true)));
        let subs = GraphQlSubscriptions::new().field("events", GraphQlType::String, |args| {
            let topic = args
                .get("topic")
                .and_then(|v| v.as_str())
                .unwrap_or("all")
                .to_string();
            let (tx, rx) = tokio::sync::mpsc::channel(4);
            tokio::spawn(async move {
                let _ = tx
                    .send(json!({ "id": 1, "topic": topic, "secret": "hidden" }))
                    .await;
            });
            rx
        });
        let schema = Arc::new(GraphQlSchema::new(query).with_subscriptions(subs));

        let payload = serde_json::json!({
            "query": "subscription { feed: events(topic: \"deploys\") { id topic } }"
        });
        let req = Request::builder()
            .method("POST")
            .uri("/graphql")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();

        let resp = graphql_handler(schema, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/event-stream; charset=utf-8")
        );

        let body_bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024)
            .await
            .expect("SSE stream body should collect");
        let sse_text = String::from_utf8_lossy(&body_bytes);
        assert!(sse_text.contains("event: next"));
        assert!(sse_text.contains(r#""feed":{"id":1,"topic":"deploys"}"#));
        assert!(!sse_text.contains("hidden"));
        assert!(sse_text.contains("event: complete"));
    }
}
