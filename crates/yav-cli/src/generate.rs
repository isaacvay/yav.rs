//! Code generation subcommand (`yav generate` / `yav g`).
//!
//! Generates routes, components, and layouts with idiomatic Yav conventions.

use std::fs;
use std::path::{Path, PathBuf};

/// Target generator kind.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum GenerateTarget {
    /// Generate a new route handler in src/routes/
    Route {
        /// Route path (e.g. "dashboard", "blog/\[slug\]", "api/users")
        path: String,
    },
    /// Generate a new functional component in src/components/
    Component {
        /// Component name (e.g. "UserCard" or "stats-card")
        name: String,
    },
    /// Generate a new layout in src/layouts/
    Layout {
        /// Layout name (e.g. "AdminLayout" or "auth")
        name: String,
    },
    /// Generate TypeScript interfaces and route types
    #[command(alias = "ts")]
    Typescript {
        /// Destination file path (default: types.d.ts)
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Export OpenAPI 3.1 specification from discovered application routes
    #[command(alias = "api")]
    Openapi {
        /// Destination file path (default: openapi.json)
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Scaffold an admin dashboard with CRUD pages for each model
    #[command(alias = "dashboard")]
    Admin {
        /// Model names to scaffold (default: all discovered models)
        #[arg(short, long)]
        models: Vec<String>,
    },
    /// AI-assisted RSX page scaffolding from a natural-language description
    Page {
        /// Page description (e.g. "analytics dashboard with 3 KPI cards and a bar chart")
        prompt: String,
        /// Target route slug under src/routes/ (optional, inferred from prompt)
        #[arg(short, long)]
        route: Option<String>,
    },
}

/// Run code generator for the selected target.
pub fn run(target: &GenerateTarget) -> Result<(), Box<dyn std::error::Error>> {
    let project_root = find_project_root().unwrap_or_else(|| PathBuf::from("."));

    match target {
        GenerateTarget::Route { path } => generate_route(&project_root, path)?,
        GenerateTarget::Component { name } => generate_component(&project_root, name)?,
        GenerateTarget::Layout { name } => generate_layout(&project_root, name)?,
        GenerateTarget::Typescript { output } => {
            generate_typescript(&project_root, output.clone())?
        }
        GenerateTarget::Openapi { output } => generate_openapi(&project_root, output.clone())?,
        GenerateTarget::Admin { models } => generate_admin(&project_root, models)?,
        GenerateTarget::Page { prompt, route } => {
            generate_ai_page(&project_root, prompt, route.as_deref())?;
        }
    }

    Ok(())
}

fn generate_route(root: &Path, raw_path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let clean_path = raw_path.trim_matches('/').replace('\\', "/");
    let segments: Vec<&str> = clean_path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() || segments.iter().any(|&s| s == ".." || s == ".") {
        return Err(
            "Invalid route path: path traversal segments ('.' or '..') are not allowed".into(),
        );
    }
    let mut file_path = root.join("src").join("routes");

    for &seg in &segments[..segments.len() - 1] {
        file_path.push(seg);
    }
    let last = segments.last().copied().unwrap_or("index");
    let file_name = if last.ends_with(".rs") {
        last.to_string()
    } else {
        format!("{last}.rs")
    };
    file_path.push(file_name);

    if let Some(parent) = file_path.parent() {
        fs::create_dir_all(parent)?;
    }

    if file_path.exists() {
        eprintln!(
            "\x1b[33m⚠️ Route file already exists: {}\x1b[0m",
            file_path.display()
        );
        return Ok(());
    }

    let route_title = to_title_case(last.trim_end_matches(".rs"));
    let code = format!(
        r#"//! Route handler for /{clean_path}

use axum::extract::Request;
use yav::prelude::*;

pub async fn handler(_req: Request) -> HtmlPage {{
    HtmlPage::new(rsx! {{
        <main class="min-h-screen p-8 bg-gray-50 dark:bg-gray-900">
            <div class="max-w-4xl mx-auto">
                <h1 class="text-3xl font-bold text-gray-900 dark:text-white">
                    "{route_title}"
                </h1>
                <p class="mt-4 text-gray-600 dark:text-gray-300">
                    "Page content for /{clean_path}."
                </p>
            </div>
        </main>
    }})
    .title("{route_title}")
}}
"#
    );

    fs::write(&file_path, code)?;
    println!("\x1b[32m✔ Created route:\x1b[0m {}", file_path.display());

    let stem = last.trim_end_matches(".rs");
    if let Some(parent) = file_path.parent() {
        let mod_file = parent.join("mod.rs");
        if !mod_file.exists() && segments.len() > 1 {
            let _ = fs::write(&mod_file, "");
        }
        let _ = ensure_mod_registered(&mod_file, stem, false);
    }

    // Also register intermediate directories in their parent mod.rs
    let mut curr_dir = root.join("src").join("routes");
    for &seg in &segments[..segments.len() - 1] {
        let parent_mod = curr_dir.join("mod.rs");
        let _ = ensure_mod_registered(&parent_mod, seg, false);
        curr_dir.push(seg);
    }

    let route_pattern = yav_router::fs_router::file_path_to_route_pattern(&clean_path);
    let mod_chain = segments
        .iter()
        .map(|s| {
            let clean = s
                .trim_end_matches(".rs")
                .replace(['[', ']'], "")
                .replace('.', "_");
            if clean.is_empty() {
                "param".to_string()
            } else {
                clean
            }
        })
        .collect::<Vec<_>>()
        .join("::");
    println!(
        "\x1b[36mℹ Active automatically via yav::auto_routes! (or wire manually: .get(\"{route_pattern}\", routes::{mod_chain}::handler))\x1b[0m"
    );

    Ok(())
}

fn generate_component(root: &Path, raw_name: &str) -> Result<(), Box<dyn std::error::Error>> {
    let pascal_name = to_pascal_case(raw_name);
    let snake_name = to_snake_case(raw_name);
    let dir = root.join("src").join("components");
    fs::create_dir_all(&dir)?;

    let file_path = dir.join(format!("{snake_name}.rs"));
    if file_path.exists() {
        eprintln!(
            "\x1b[33m⚠️ Component file already exists: {}\x1b[0m",
            file_path.display()
        );
        return Ok(());
    }

    let code = format!(
        r#"//! {pascal_name} component.

use yav::prelude::*;

#[derive(Clone, Default, PartialEq)]
pub struct {pascal_name}Props {{
    pub class: String,
    pub children: Vec<Node>,
}}

#[component]
pub fn {pascal_name}(props: {pascal_name}Props) -> Node {{
    rsx! {{
        <div class={{format!("rounded-lg border border-gray-200 bg-white p-6 shadow-sm dark:border-gray-700 dark:bg-gray-800 {{}}", props.class)}}>
            <h3 class="text-lg font-semibold text-gray-900 dark:text-white mb-2">
                "{pascal_name}"
            </h3>
            <div class="text-gray-600 dark:text-gray-300">
                {{props.children}}
            </div>
        </div>
    }}
}}
"#
    );

    fs::write(&file_path, code)?;
    println!(
        "\x1b[32m✔ Created component:\x1b[0m {}",
        file_path.display()
    );

    let mod_file = dir.join("mod.rs");
    let _ = ensure_mod_registered(&mod_file, &snake_name, true);

    Ok(())
}

fn generate_layout(root: &Path, raw_name: &str) -> Result<(), Box<dyn std::error::Error>> {
    let pascal_name = to_pascal_case(raw_name);
    let snake_name = to_snake_case(raw_name);
    let dir = root.join("src").join("layouts");
    fs::create_dir_all(&dir)?;

    let file_path = dir.join(format!("{snake_name}.rs"));
    if file_path.exists() {
        eprintln!(
            "\x1b[33m⚠️ Layout file already exists: {}\x1b[0m",
            file_path.display()
        );
        return Ok(());
    }

    let code = format!(
        r#"//! {pascal_name} layout.

use yav::prelude::*;

#[derive(Clone, Default, PartialEq)]
pub struct {pascal_name}Props {{
    pub children: Vec<Node>,
}}

#[component]
pub fn {pascal_name}(props: {pascal_name}Props) -> Node {{
    rsx! {{
        <div class="min-h-screen flex flex-col bg-gray-50 dark:bg-gray-900">
            <header class="border-b border-gray-200 bg-white px-6 py-4 shadow-sm dark:border-gray-700 dark:bg-gray-800">
                <div class="max-w-7xl mx-auto flex items-center justify-between">
                    <span class="font-bold text-lg text-gray-900 dark:text-white">
                        "Yav Application"
                    </span>
                </div>
            </header>
            <main class="flex-1 max-w-7xl w-full mx-auto p-6">
                {{props.children}}
            </main>
        </div>
    }}
}}
"#
    );

    fs::write(&file_path, code)?;
    println!("\x1b[32m✔ Created layout:\x1b[0m {}", file_path.display());

    let mod_file = dir.join("mod.rs");
    let _ = ensure_mod_registered(&mod_file, &snake_name, true);

    Ok(())
}

fn ensure_mod_registered(
    mod_file: &Path,
    mod_name: &str,
    reexport: bool,
) -> Result<(), std::io::Error> {
    if !mod_file.exists() {
        return Ok(());
    }
    let existing = fs::read_to_string(mod_file)?;

    // Handle parameter syntax like [slug] or [...path] using #[path = "..."] attribute
    let (mod_ident, path_attr) =
        if mod_name.contains('[') || mod_name.contains(']') || mod_name.contains('.') {
            let clean = mod_name.replace(['[', ']'], "").replace('.', "_");
            let ident = if clean.is_empty() {
                "param".to_string()
            } else if clean.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                format!("route_{clean}")
            } else {
                clean
            };
            (ident, Some(format!("{mod_name}.rs")))
        } else {
            (mod_name.to_string(), None)
        };

    let decl = match path_attr {
        Some(file) => {
            if reexport {
                format!("#[path = \"{file}\"]\npub mod {mod_ident};\npub use {mod_ident}::*;")
            } else {
                format!("#[path = \"{file}\"]\npub mod {mod_ident};")
            }
        }
        None => {
            if reexport {
                format!("pub mod {mod_ident};\npub use {mod_ident}::*;")
            } else {
                format!("pub mod {mod_ident};")
            }
        }
    };

    if !existing.contains(&format!("pub mod {mod_ident}"))
        && !existing.contains(&format!("mod {mod_ident}"))
    {
        let mut updated = existing;
        if !updated.ends_with('\n') && !updated.is_empty() {
            updated.push('\n');
        }
        updated.push_str(&decl);
        updated.push('\n');
        fs::write(mod_file, updated)?;
        println!(
            "\x1b[32m✔ Registered module:\x1b[0m '{}' in {}",
            mod_ident,
            mod_file.display()
        );
    }
    Ok(())
}

fn find_project_root() -> Option<PathBuf> {
    let mut curr = std::env::current_dir().ok()?;
    loop {
        if curr.join("package.yavml").exists()
            || curr.join("package.yav").exists()
            || curr.join("yav.toml").exists()
        {
            return Some(curr);
        }
        if !curr.pop() {
            break;
        }
    }
    None
}

fn to_pascal_case(s: &str) -> String {
    let mut result = String::new();
    let mut capitalize = true;
    for c in s.chars() {
        if c == '-' || c == '_' || c == ' ' {
            capitalize = true;
        } else if capitalize {
            result.push(c.to_ascii_uppercase());
            capitalize = false;
        } else {
            result.push(c);
        }
    }
    result
}

fn to_snake_case(s: &str) -> String {
    let mut result = String::new();
    let mut prev_is_lower = false;
    for c in s.chars() {
        if c == '-' || c == ' ' {
            result.push('_');
            prev_is_lower = false;
        } else if c.is_uppercase() {
            if prev_is_lower {
                result.push('_');
            }
            result.push(c.to_ascii_lowercase());
            prev_is_lower = false;
        } else {
            result.push(c);
            prev_is_lower = true;
        }
    }
    result
}

fn to_title_case(s: &str) -> String {
    let mut result = String::new();
    let mut capitalize = true;
    for c in s.chars() {
        if c == '-' || c == '_' || c == '/' || c == '[' || c == ']' {
            if !result.ends_with(' ') && !result.is_empty() {
                result.push(' ');
            }
            capitalize = true;
        } else if capitalize {
            result.push(c.to_ascii_uppercase());
            capitalize = false;
        } else {
            result.push(c);
        }
    }
    result.trim().to_string()
}

/// Discover all route patterns from `src/routes/`.
pub fn scan_route_patterns(root: &Path) -> Vec<String> {
    let routes_dir = root.join("src").join("routes");
    let mut patterns = Vec::new();
    if routes_dir.exists() && routes_dir.is_dir() {
        collect_patterns_recursive(&routes_dir, &routes_dir, &mut patterns);
    }
    if patterns.is_empty() {
        patterns.push("/".to_string());
    }
    patterns.sort();
    patterns.dedup();
    patterns
}

fn collect_patterns_recursive(base_dir: &Path, current_dir: &Path, acc: &mut Vec<String>) {
    if let Ok(entries) = fs::read_dir(current_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_patterns_recursive(base_dir, &path, acc);
            } else if path
                .extension()
                .is_some_and(|ext| ext == "rs" || ext == "yav" || ext == "rsx")
            {
                if let Ok(rel) = path.strip_prefix(base_dir) {
                    let mut segments = Vec::new();
                    let mut is_optional_catch_all = false;
                    for comp in rel.components() {
                        let s = comp.as_os_str().to_str().unwrap_or("");
                        let clean = s
                            .strip_suffix(".rs")
                            .or_else(|| s.strip_suffix(".yav"))
                            .or_else(|| s.strip_suffix(".rsx"))
                            .unwrap_or(s);
                        if clean == "page" || clean == "index" || clean == "mod" {
                            continue;
                        }
                        if clean.starts_with('@') && clean.len() > 1 {
                            continue;
                        }
                        let clean = clean
                            .strip_prefix("(...)")
                            .or_else(|| clean.strip_prefix("(..)"))
                            .or_else(|| clean.strip_prefix("(.)"))
                            .unwrap_or(clean);
                        if clean.is_empty() {
                            continue;
                        }
                        if clean.starts_with('(') && clean.ends_with(')') && clean.len() >= 2 {
                            continue;
                        }
                        if clean.starts_with("[[...") && clean.ends_with("]]") && clean.len() > 7 {
                            let slug = &clean[5..clean.len() - 2];
                            is_optional_catch_all = true;
                            segments.push(format!("*{slug}"));
                        } else if clean.starts_with("___")
                            && clean.ends_with("___")
                            && clean.len() > 6
                        {
                            let slug = &clean[3..clean.len() - 3];
                            is_optional_catch_all = true;
                            segments.push(format!("*{slug}"));
                        } else if clean.starts_with('[') && clean.ends_with(']') && clean.len() >= 2
                        {
                            let inner = &clean[1..clean.len() - 1];
                            if let Some(slug) = inner.strip_prefix("...") {
                                segments.push(format!("*{}", slug));
                            } else {
                                segments.push(format!(":{}", inner));
                            }
                        } else {
                            segments.push(clean.to_string());
                        }
                    }
                    if is_optional_catch_all {
                        let base_segs = &segments[..segments.len().saturating_sub(1)];
                        let base_pattern = if base_segs.is_empty() {
                            "/".to_string()
                        } else {
                            format!("/{}", base_segs.join("/"))
                        };
                        acc.push(base_pattern);
                    }
                    let pattern = if segments.is_empty() {
                        "/".to_string()
                    } else {
                        format!("/{}", segments.join("/"))
                    };
                    acc.push(pattern);
                }
            }
        }
    }
}

/// Discover all `#[server]` and `#[server("/path")]` RPC functions in `src/`.
pub fn scan_server_functions(root: &Path) -> Vec<(String, String)> {
    let src_dir = root.join("src");
    let mut fns = Vec::new();
    if src_dir.exists() && src_dir.is_dir() {
        collect_server_fns_recursive(&src_dir, &mut fns);
    }
    fns.sort();
    fns.dedup();
    fns
}

fn collect_server_fns_recursive(dir: &Path, acc: &mut Vec<(String, String)>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_server_fns_recursive(&path, acc);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                if let Ok(content) = fs::read_to_string(&path) {
                    let lines: Vec<&str> = content.lines().collect();
                    for (i, line) in lines.iter().enumerate() {
                        let trimmed = line.trim();
                        if trimmed.starts_with("#[server") || trimmed.starts_with("#[yav::server") {
                            let custom_path = if let Some(q1) = trimmed.find('"') {
                                let rest = &trimmed[q1 + 1..];
                                rest.find('"').map(|q2| rest[..q2].to_string())
                            } else {
                                None
                            };
                            for next_line in lines.iter().skip(i + 1).take(5) {
                                if let Some(fn_idx) = next_line.find("fn ") {
                                    let after_fn = &next_line[fn_idx + 3..];
                                    let fn_name: String = after_fn
                                        .chars()
                                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                                        .collect();
                                    if !fn_name.is_empty() {
                                        let endpoint = custom_path
                                            .unwrap_or_else(|| format!("/_server/{fn_name}"));
                                        let normalized = if endpoint.starts_with('/') {
                                            endpoint
                                        } else {
                                            format!("/{endpoint}")
                                        };
                                        acc.push((normalized, fn_name));
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A model struct field discovered from `#[derive(...)]` declarations in `src/`.
#[derive(Debug, Clone)]
pub struct ScannedField {
    pub name: String,
    pub rust_type: String,
    pub optional: bool,
}

/// A serialized/schema model struct discovered in `src/`.
#[derive(Debug, Clone)]
pub struct ScannedModel {
    pub name: String,
    pub fields: Vec<ScannedField>,
}

/// Discover `pub struct` types in `src/` annotated with `Serialize`, `Deserialize`,
/// `ApiSchema`, `JsonSchema`, or `TS` so `yav generate` emits typed schemas & TS interfaces.
pub fn scan_api_models(root: &Path) -> Vec<ScannedModel> {
    let src_dir = root.join("src");
    let mut models = Vec::new();
    if src_dir.exists() && src_dir.is_dir() {
        collect_models_recursive(&src_dir, &mut models);
    }
    models.sort_by(|a, b| a.name.cmp(&b.name));
    models.dedup_by(|a, b| a.name == b.name);
    models
}

fn syn_type_to_rust_string(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(tp) => {
            let mut segs = Vec::new();
            for seg in &tp.path.segments {
                let name = seg.ident.to_string();
                match &seg.arguments {
                    syn::PathArguments::AngleBracketed(args) => {
                        let inner: Vec<String> = args
                            .args
                            .iter()
                            .filter_map(|a| match a {
                                syn::GenericArgument::Type(t) => Some(syn_type_to_rust_string(t)),
                                _ => None,
                            })
                            .collect();
                        if inner.is_empty() {
                            segs.push(name);
                        } else {
                            segs.push(format!("{name}<{}>", inner.join(", ")));
                        }
                    }
                    _ => segs.push(name),
                }
            }
            segs.join("::")
        }
        syn::Type::Reference(tr) => {
            format!("&{}", syn_type_to_rust_string(&tr.elem))
        }
        _ => "unknown".to_string(),
    }
}

fn has_api_schema_derive(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("derive") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if let Some(last) = meta.path.segments.last() {
                if matches!(
                    last.ident.to_string().as_str(),
                    "Serialize" | "Deserialize" | "ApiSchema" | "JsonSchema" | "TS" | "Model"
                ) {
                    found = true;
                }
            }
            Ok(())
        });
        found
    })
}

fn collect_models_recursive(dir: &Path, acc: &mut Vec<ScannedModel>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_models_recursive(&path, acc);
            continue;
        }
        if !path.extension().is_some_and(|e| e == "rs") {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(parsed) = syn::parse_file(&content) else {
            continue;
        };
        for item in &parsed.items {
            let syn::Item::Struct(st) = item else {
                continue;
            };
            if !has_api_schema_derive(&st.attrs) {
                continue;
            }
            let syn::Fields::Named(ref named) = st.fields else {
                continue;
            };
            let mut fields = Vec::new();
            for field in &named.named {
                let Some(ident) = field.ident.as_ref() else {
                    continue;
                };
                let mut skip = false;
                let mut field_name = ident.to_string();
                for attr in &field.attrs {
                    if attr.path().is_ident("serde") {
                        let _ = attr.parse_nested_meta(|meta| {
                            if meta.path.is_ident("skip") {
                                skip = true;
                            } else if meta.path.is_ident("rename") {
                                let _eq: syn::Token![=] = meta.input.parse()?;
                                let lit: syn::LitStr = meta.input.parse()?;
                                field_name = lit.value();
                            }
                            Ok(())
                        });
                    }
                }
                if skip {
                    continue;
                }
                let raw_ty = syn_type_to_rust_string(&field.ty);
                let (optional, inner_ty) = if let Some(inner) = raw_ty
                    .strip_prefix("Option<")
                    .and_then(|s| s.strip_suffix('>'))
                {
                    (true, inner.trim().to_string())
                } else {
                    (false, raw_ty)
                };
                fields.push(ScannedField {
                    name: field_name,
                    rust_type: inner_ty,
                    optional,
                });
            }
            if !fields.is_empty() {
                acc.push(ScannedModel {
                    name: st.ident.to_string(),
                    fields,
                });
            }
        }
    }
}

fn rust_type_to_ts(ty: &str) -> String {
    let t = ty.trim();
    if let Some(inner) = t.strip_prefix("Vec<").and_then(|s| s.strip_suffix('>')) {
        return format!("{}[]", rust_type_to_ts(inner));
    }
    match t {
        "String" | "&str" | "&'static str" | "char" => "string".to_string(),
        "bool" => "boolean".to_string(),
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" | "f32" | "f64" => "number".to_string(),
        "serde_json::Value" | "Value" => "unknown".to_string(),
        other if other.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => other.to_string(),
        _ => "unknown".to_string(),
    }
}

fn rust_type_to_openapi(ty: &str) -> serde_json::Value {
    let t = ty.trim();
    if let Some(inner) = t.strip_prefix("Vec<").and_then(|s| s.strip_suffix('>')) {
        return serde_json::json!({ "type": "array", "items": rust_type_to_openapi(inner) });
    }
    match t {
        "String" | "&str" | "&'static str" | "char" => serde_json::json!({ "type": "string" }),
        "bool" => serde_json::json!({ "type": "boolean" }),
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" => serde_json::json!({ "type": "integer" }),
        "f32" | "f64" => serde_json::json!({ "type": "number" }),
        "serde_json::Value" | "Value" => serde_json::json!({}),
        other if other.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
            serde_json::json!({ "$ref": format!("#/components/schemas/{other}") })
        }
        _ => serde_json::json!({ "type": "object" }),
    }
}

/// Generate TypeScript interface declarations for routes, actions, and models.
pub fn generate_typescript(
    root: &Path,
    output: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let out_path = output
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("types.d.ts"));

    let routes = scan_route_patterns(root);
    let mut route_union = routes
        .iter()
        .map(|r| format!("  | \"{}\"", r))
        .collect::<Vec<_>>()
        .join("\n");

    if route_union.is_empty() {
        route_union = "  | \"/\"".to_string();
    }

    let mut ts = String::new();
    ts.push_str("// Auto-generated by Yav CLI (yav codegen --ts). Do not edit manually.\n\n");
    ts.push_str("/**\n * Strongly typed union of all discovered application routes.\n */\n");
    ts.push_str(&format!("export type YavRoute =\n{};\n\n", route_union));

    ts.push_str(
        r#"/**
 * Standard server action response payload.
 */
export type ActionResponse<T = Record<string, unknown>> =
  | { type: "redirect"; url: string }
  | { type: "errors"; errors: Record<string, string[]> }
  | { type: "data"; data: T }
  | { type: "html"; fragment: string };

/**
 * Validation error map indexed by field name.
 */
export type FormErrors = Record<string, string[]>;

/**
 * Client-side route navigation params mapping.
 */
export type RouteParams = {
"#,
    );

    for route in &routes {
        if route.contains(':') || route.contains('*') {
            let mut params = Vec::new();
            for seg in route.split('/') {
                if let Some(param) = seg.strip_prefix(':') {
                    params.push(format!("{}: string", param));
                } else if let Some(slug) = seg.strip_prefix('*') {
                    params.push(format!("{}: string", slug));
                }
            }
            ts.push_str(&format!("  \"{}\": {{ {} }};\n", route, params.join("; ")));
        } else {
            ts.push_str(&format!("  \"{}\": Record<string, never>;\n", route));
        }
    }
    ts.push_str("};\n");

    let server_fns = scan_server_functions(root);
    if !server_fns.is_empty() {
        ts.push_str("\n/**\n * Discovered #[server] RPC endpoints.\n */\nexport type YavServerEndpoints = {\n");
        for (endpoint, fn_name) in &server_fns {
            ts.push_str(&format!("  \"{}\": \"{}\";\n", fn_name, endpoint));
        }
        ts.push_str("};\n");
    }

    let models = scan_api_models(root);
    for model in &models {
        ts.push_str(&format!("\nexport interface {} {{\n", model.name));
        for field in &model.fields {
            let q = if field.optional { "?" } else { "" };
            ts.push_str(&format!(
                "  {}{}: {};\n",
                field.name,
                q,
                rust_type_to_ts(&field.rust_type)
            ));
        }
        ts.push_str("}\n");
    }

    fs::write(&out_path, ts)?;
    println!(
        "\x1b[32m✔ Generated TypeScript definitions:\x1b[0m {}",
        out_path.display()
    );
    Ok(())
}

/// Export OpenAPI 3.1 specification JSON from application routes.
pub fn generate_openapi(
    root: &Path,
    output: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let out_path = output
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("openapi.json"));

    let routes_dir = root.join("src").join("routes");
    let inspected = crate::routes_cmd::inspect_routes(&routes_dir);
    let route_methods: Vec<(String, Vec<String>)> = if inspected.is_empty() {
        scan_route_patterns(root)
            .into_iter()
            .map(|p| (p, vec!["get".to_string()]))
            .collect()
    } else {
        inspected
            .into_iter()
            .map(|row| {
                let m = row
                    .methods
                    .split(',')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                (row.pattern, m)
            })
            .collect()
    };

    let mut paths_obj = serde_json::Map::new();

    for (route, methods) in route_methods {
        // Convert :id to {id} for OpenAPI standards
        let mut openapi_path = String::new();
        let mut path_params = Vec::new();

        for seg in route.split('/') {
            if seg.is_empty() {
                continue;
            }
            openapi_path.push('/');
            if let Some(param) = seg.strip_prefix(':') {
                openapi_path.push('{');
                openapi_path.push_str(param);
                openapi_path.push('}');
                path_params.push(param.to_string());
            } else if let Some(slug) = seg.strip_prefix('*') {
                openapi_path.push('{');
                openapi_path.push_str(slug);
                openapi_path.push('}');
                path_params.push(slug.to_string());
            } else {
                openapi_path.push_str(seg);
            }
        }
        if openapi_path.is_empty() {
            openapi_path = "/".to_string();
        }

        let mut path_item = serde_json::Map::new();
        for method in methods {
            let mut op = serde_json::json!({
                "summary": format!("{} handler for {}", method.to_uppercase(), route),
                "operationId": format!("{}_{}", method, route.replace('/', "_").replace([':', '*', '{', '}'], "")),
                "responses": {
                    "200": {
                        "description": "Successful HTML or JSON response",
                        "content": {
                            "text/html": {
                                "schema": { "type": "string" }
                            }
                        }
                    }
                }
            });

            if !path_params.is_empty() {
                let params_json: Vec<serde_json::Value> = path_params
                    .iter()
                    .map(|p| {
                        serde_json::json!({
                            "name": p,
                            "in": "path",
                            "required": true,
                            "schema": { "type": "string" }
                        })
                    })
                    .collect();
                op["parameters"] = serde_json::Value::Array(params_json);
            }
            path_item.insert(method, op);
        }
        paths_obj.insert(openapi_path, serde_json::Value::Object(path_item));
    }

    // Also include discovered #[server] RPC functions as POST operations
    for (endpoint, fn_name) in scan_server_functions(root) {
        let post_op = serde_json::json!({
            "summary": format!("Server RPC Action `{}`", fn_name),
            "operationId": format!("server_post_{}", fn_name),
            "requestBody": {
                "required": false,
                "content": {
                    "application/x-www-form-urlencoded": {
                        "schema": { "type": "object" }
                    },
                    "application/json": {
                        "schema": { "type": "object" }
                    }
                }
            },
            "responses": {
                "200": {
                    "description": "Successful Server Action response"
                },
                "422": {
                    "description": "Form validation error"
                }
            }
        });
        let entry = paths_obj
            .entry(endpoint)
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let serde_json::Value::Object(ref mut map) = entry {
            map.insert("post".to_string(), post_op);
        }
    }

    let models = scan_api_models(root);
    let mut schemas_obj = serde_json::Map::new();
    for model in &models {
        let mut props = serde_json::Map::new();
        let mut required = Vec::new();
        for field in &model.fields {
            props.insert(field.name.clone(), rust_type_to_openapi(&field.rust_type));
            if !field.optional {
                required.push(serde_json::Value::String(field.name.clone()));
            }
        }
        schemas_obj.insert(
            model.name.clone(),
            serde_json::json!({
                "type": "object",
                "properties": props,
                "required": required
            }),
        );
    }

    let spec = serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Yav Application API",
            "description": "Auto-generated OpenAPI specification from Yav routes and serialized models",
            "version": "1.0.0"
        },
        "paths": paths_obj,
        "components": {
            "schemas": schemas_obj
        }
    });

    let json_text = serde_json::to_string_pretty(&spec)?;
    fs::write(&out_path, json_text)?;
    println!(
        "\x1b[32m✔ Exported OpenAPI specification:\x1b[0m {}",
        out_path.display()
    );
    Ok(())
}

/// Scaffold an admin dashboard with CRUD pages for each discovered model.
///
/// Creates:
/// - `src/routes/admin/page.rs` — admin index with links to each model
/// - `src/routes/admin/<model>/page.rs` — list view with DataGrid
/// - `src/routes/admin/<model>/[id].rs` — detail/edit view
/// - `src/layouts/admin_layout.rs` — admin-specific layout with sidebar
fn generate_admin(root: &Path, model_names: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let models = scan_api_models(root);
    let filtered: Vec<&ScannedModel> = if model_names.is_empty() {
        models.iter().collect()
    } else {
        models
            .iter()
            .filter(|m| model_names.iter().any(|n| n.eq_ignore_ascii_case(&m.name)))
            .collect()
    };

    if filtered.is_empty() && model_names.is_empty() {
        println!(
            "\x1b[33m⚠ No models found.\x1b[0m Add `#[derive(Model)]` or \
             `#[derive(Serialize, Deserialize)]` structs to your project first."
        );
        return Ok(());
    }

    // --- Admin layout ---
    let layout_dir = root.join("src").join("layouts");
    fs::create_dir_all(&layout_dir)?;
    let sidebar_links: Vec<String> = filtered
        .iter()
        .map(|m| {
            let snake = to_snake_case(&m.name);
            format!(
                r#"                    <li><a href="/admin/{snake}" class="admin-nav-link">"{}"</a></li>"#,
                m.name
            )
        })
        .collect();
    let layout_content = format!(
        r#"use yav::prelude::*;

#[component]
pub fn AdminLayout(children: Node) -> Node {{
    rsx! {{
        <html lang="en">
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                <title>"Yav Admin"</title>
                <style>"
                    body {{ font-family: system-ui, -apple-system, sans-serif; margin: 0; display: flex; min-height: 100vh; }}
                    .admin-sidebar {{ width: 240px; background: #1a1a2e; color: #fff; padding: 1rem; }}
                    .admin-sidebar h2 {{ font-size: 1.2rem; margin-bottom: 1.5rem; }}
                    .admin-sidebar ul {{ list-style: none; padding: 0; }}
                    .admin-sidebar li {{ margin-bottom: 0.5rem; }}
                    .admin-nav-link {{ color: #a0aec0; text-decoration: none; padding: 0.5rem; display: block; border-radius: 4px; }}
                    .admin-nav-link:hover {{ background: #2d2d44; color: #fff; }}
                    .admin-main {{ flex: 1; padding: 2rem; background: #f7fafc; }}
                    .admin-card {{ background: #fff; border-radius: 8px; padding: 1.5rem; box-shadow: 0 1px 3px rgba(0,0,0,0.1); margin-bottom: 1rem; }}
                    .admin-table {{ width: 100%; border-collapse: collapse; }}
                    .admin-table th, .admin-table td {{ padding: 0.75rem; text-align: left; border-bottom: 1px solid #e2e8f0; }}
                    .admin-table th {{ background: #edf2f7; font-weight: 600; }}
                    .admin-btn {{ padding: 0.5rem 1rem; border: none; border-radius: 4px; cursor: pointer; font-size: 0.875rem; }}
                    .admin-btn-primary {{ background: #3182ce; color: #fff; }}
                    .admin-btn-danger {{ background: #e53e3e; color: #fff; }}
                "</style>
            </head>
            <body>
                <nav class="admin-sidebar">
                    <h2>"⚡ Yav Admin"</h2>
                    <ul>
                        <li><a href="/admin" class="admin-nav-link">"Dashboard"</a></li>
{}
                    </ul>
                </nav>
                <main class="admin-main">
                    {{children}}
                </main>
            </body>
        </html>
    }}
}}
"#,
        sidebar_links.join("\n")
    );
    let layout_path = layout_dir.join("admin_layout.rs");
    fs::write(&layout_path, layout_content)?;
    println!(
        "\x1b[32m✔ Created admin layout:\x1b[0m {}",
        layout_path.display()
    );

    // --- Admin index page ---
    let admin_routes = root.join("src").join("routes").join("admin");
    fs::create_dir_all(&admin_routes)?;

    let model_cards: Vec<String> = filtered
        .iter()
        .map(|m| {
            let snake = to_snake_case(&m.name);
            let field_count = m.fields.len();
            format!(
                r#"                <div class="admin-card">
                    <h3>"{}"</h3>
                    <p>"{{format!("{field_count} fields")}}"</p>
                    <a href="/admin/{snake}" class="admin-btn admin-btn-primary">"Manage"</a>
                </div>"#,
                m.name
            )
        })
        .collect();

    let index_content = format!(
        r#"use yav::prelude::*;

pub fn page() -> Node {{
    rsx! {{
        <h1>"Admin Dashboard"</h1>
        <p>"{{format!("Managing {{}} models", {})}}"</p>
        <div style="display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 1rem;">
{}
        </div>
    }}
}}
"#,
        filtered.len(),
        model_cards.join("\n")
    );
    fs::write(admin_routes.join("page.rs"), index_content)?;
    println!("\x1b[32m✔ Created admin index:\x1b[0m src/routes/admin/page.rs");

    // --- Per-model CRUD pages ---
    for model in &filtered {
        let snake = to_snake_case(&model.name);
        let model_dir = admin_routes.join(&snake);
        fs::create_dir_all(&model_dir)?;

        // List page with DataGrid
        let header_cells: Vec<String> = model
            .fields
            .iter()
            .map(|f| format!(r#"                        <th>"{}""</th>"#, f.name))
            .collect();
        let list_content = format!(
            r#"use yav::prelude::*;

pub fn page() -> Node {{
    rsx! {{
        <div class="admin-card">
            <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 1rem;">
                <h1>"{}"</h1>
                <a href="/admin/{snake}/new" class="admin-btn admin-btn-primary">"+ New"</a>
            </div>
            <table class="admin-table">
                <thead>
                    <tr>
{}
                        <th>"Actions"</th>
                    </tr>
                </thead>
                <tbody>
                    // Rows will be populated from database query
                </tbody>
            </table>
        </div>
    }}
}}
"#,
            model.name,
            header_cells.join("\n")
        );
        fs::write(model_dir.join("page.rs"), list_content)?;
        println!("\x1b[32m✔ Created admin list:\x1b[0m src/routes/admin/{snake}/page.rs");

        // Detail/edit page
        let form_fields: Vec<String> = model
            .fields
            .iter()
            .filter(|f| f.name != "id" && f.name != "created_at" && f.name != "updated_at")
            .map(|f| {
                let input_type = match f.rust_type.as_str() {
                    "i32" | "i64" | "u32" | "u64" | "f32" | "f64" => "number",
                    "bool" => "checkbox",
                    _ if f.name.contains("email") => "email",
                    _ if f.name.contains("password") => "password",
                    _ if f.name.contains("url") || f.name.contains("link") => "url",
                    _ if f.name.contains("date") => "date",
                    _ => "text",
                };
                format!(
                    r#"                <div style="margin-bottom: 1rem;">
                    <label style="display: block; font-weight: 600; margin-bottom: 0.25rem;">"{}"</label>
                    <input type="{input_type}" name="{}" style="width: 100%; padding: 0.5rem; border: 1px solid #e2e8f0; border-radius: 4px;" />
                </div>"#,
                    f.name, f.name
                )
            })
            .collect();
        let detail_content = format!(
            r#"use axum::response::Redirect;
use yav::prelude::*;

pub async fn get() -> HtmlPage {{
    HtmlPage::new(rsx! {{
        <div class="admin-card">
            <h1>"Edit {}"</h1>
            <form method="post" action="/admin/{snake}">
{}
                <div style="display: flex; gap: 0.5rem;">
                    <button type="submit" class="admin-btn admin-btn-primary">"Save"</button>
                    <a href="/admin/{snake}" class="admin-btn">"Cancel"</a>
                </div>
            </form>
        </div>
    }})
    .title("Edit {}")
}}

pub async fn post() -> Redirect {{
    // Persist updated fields to your database model here
    Redirect::to("/admin/{snake}")
}}
"#,
            model.name,
            form_fields.join("\n"),
            model.name
        );
        fs::write(model_dir.join("[id].rs"), detail_content)?;
        println!("\x1b[32m✔ Created admin detail:\x1b[0m src/routes/admin/{snake}/[id].rs");
    }

    let _ = ensure_mod_registered(
        &root.join("src").join("routes").join("mod.rs"),
        "admin",
        false,
    );
    println!(
        "\n\x1b[32m✔ Admin dashboard scaffolded!\x1b[0m {} model(s) configured (auto-discovered via `yav::auto_routes!`).",
        filtered.len()
    );
    Ok(())
}

/// Generate a complete RSX page file from a natural-language specification.
pub fn generate_ai_page(
    root: &Path,
    prompt: &str,
    explicit_route: Option<&str>,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let lower = prompt.to_ascii_lowercase();
    let route_slug = explicit_route
        .map(|s| s.trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if lower.contains("dashboard") || lower.contains("kpi") {
                "dashboard".to_string()
            } else if lower.contains("chat") || lower.contains("ai") {
                "chat".to_string()
            } else if lower.contains("login") || lower.contains("auth") {
                "login".to_string()
            } else if lower.contains("pricing") || lower.contains("tarif") {
                "pricing".to_string()
            } else {
                "generated_page".to_string()
            }
        });

    let safe_slug: String = route_slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '/' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe_slug.contains("..") {
        return Err("Invalid route path".into());
    }

    let kpi_count = lower
        .split_whitespace()
        .find_map(|w| w.parse::<usize>().ok())
        .filter(|&n| (1..=8).contains(&n))
        .unwrap_or(3);

    let wants_kpi = lower.contains("kpi")
        || lower.contains("stat")
        || lower.contains("metric")
        || lower.contains("dashboard");
    let wants_chart =
        lower.contains("chart") || lower.contains("graph") || lower.contains("analytics");
    let wants_table = lower.contains("table") || lower.contains("list") || lower.contains("grid");
    let wants_chat = lower.contains("chat") || lower.contains("assistant");
    let wants_form = lower.contains("form") || lower.contains("contact") || lower.contains("login");

    let mut sections = Vec::new();
    let mut bindings = Vec::new();

    if wants_kpi {
        let mut cards = Vec::new();
        for i in 1..=kpi_count {
            cards.push(format!(
                "            <StatCard title=\"KPI #{i}\" value=\"1,240\" trend=\"+12%\" />"
            ));
        }
        sections.push(format!(
            "        <section class=\"grid grid-cols-1 md:grid-cols-{kpi_count} gap-4 mb-8\">\n{}\n        </section>",
            cards.join("\n")
        ));
    }

    if wants_chart {
        bindings.push(
            r#"    let chart_node = bar_chart(vec![
        ChartPoint::new("Mon", 42.0),
        ChartPoint::new("Tue", 68.0),
        ChartPoint::new("Wed", 91.0),
        ChartPoint::new("Thu", 84.0),
    ])
    .render();"#,
        );
        sections.push(
            "        <section class=\"rounded-xl border border-slate-200 dark:border-slate-800 p-6 mb-8\">\n            <h2 class=\"text-lg font-semibold mb-4\">\"Analytics Overview\"</h2>\n            {chart_node}\n        </section>".to_string(),
        );
    }

    if wants_table {
        sections.push(
            "        <section class=\"rounded-xl border border-slate-200 dark:border-slate-800 p-6 mb-8\">\n            <h2 class=\"text-lg font-semibold mb-4\">\"Records\"</h2>\n            <p class=\"text-sm text-slate-500\">\"Connect your #[derive(Model)] query rows here.\"</p>\n        </section>".to_string(),
        );
    }

    if wants_chat {
        bindings.push(
            r#"    let chat_node = AiChat::new("/api/ai/stream")
        .placeholder("Ask the AI assistant...")
        .render();"#,
        );
        sections.push(
            "        <section class=\"mb-8\">\n            {chat_node}\n        </section>"
                .to_string(),
        );
    }

    if wants_form || sections.is_empty() {
        sections.push(
            "        <section class=\"max-w-lg rounded-xl border border-slate-200 dark:border-slate-800 p-6\">\n            <form method=\"post\" class=\"space-y-4\">\n                <input type=\"text\" name=\"name\" placeholder=\"Name\" required class=\"w-full rounded-lg border px-3 py-2\" />\n                <button type=\"submit\" class=\"rounded-lg bg-indigo-600 px-4 py-2 text-white font-medium\">\"Submit\"</button>\n            </form>\n        </section>".to_string(),
        );
    }

    let title = to_title_case(&safe_slug);
    let escaped_prompt = prompt.replace('\\', "\\\\").replace('"', "\\\"");
    let heuristic_rs = format!(
        r#"//! Auto-scaffolded page from prompt

use yav::prelude::*;

pub fn page() -> Node {{
{bindings}
    rsx! {{
        <main class="max-w-6xl mx-auto px-6 py-10">
            <h1 class="text-3xl font-bold tracking-tight mb-2">"{title}"</h1>
            <p class="text-slate-500 mb-8">"{escaped_prompt}"</p>
{sections}
        </main>
    }}
}}
"#,
        bindings = bindings.join("\n"),
        sections = sections.join("\n"),
    );

    let mut used_llm = false;
    let page_rs = if let Some(ai_code) = try_generate_page_with_llm(prompt) {
        used_llm = true;
        ai_code
    } else {
        heuristic_rs
    };

    let target_file = root
        .join("src")
        .join("routes")
        .join(format!("{safe_slug}.rs"));
    if let Some(parent) = target_file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&target_file, page_rs)?;
    if used_llm {
        println!(
            "\x1b[32m✔ AI Page generated via LLM API:\x1b[0m {}",
            target_file.display()
        );
    } else {
        println!(
            "\x1b[32m✔ Page scaffolded (local heuristic — set OPENAI_API_KEY for LLM generation):\x1b[0m {}",
            target_file.display()
        );
    }
    Ok(target_file)
}

fn try_generate_page_with_llm(prompt: &str) -> Option<String> {
    let api_key = std::env::var("OPENAI_API_KEY")
        .or_else(|_| std::env::var("YAV_LLM_API_KEY"))
        .ok()
        .filter(|s| !s.trim().is_empty())?;
    let endpoint = std::env::var("YAV_LLM_ENDPOINT")
        .unwrap_or_else(|_| "https://api.openai.com/v1/chat/completions".to_string());
    let model = std::env::var("YAV_LLM_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_string());
    let prompt_owned = prompt.to_string();

    let handle = std::thread::spawn(move || -> Option<String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        rt.block_on(async move {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(20))
                .build()
                .ok()?;
            let body = serde_json::json!({
                "model": model,
                "temperature": 0.2,
                "messages": [
                    {
                        "role": "system",
                        "content": "Return only valid Rust source code for a Yav.rs route file importing `use yav::prelude::*;` and exporting `pub fn page() -> Node` with Tailwind classes inside `rsx! { ... }`. Do not wrap in markdown fences."
                    },
                    {
                        "role": "user",
                        "content": prompt_owned
                    }
                ]
            });
            let resp = client
                .post(&endpoint)
                .bearer_auth(&api_key)
                .json(&body)
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let json: serde_json::Value = resp.json().await.ok()?;
            let content = json["choices"][0]["message"]["content"].as_str()?;
            let cleaned = content
                .trim()
                .trim_start_matches("```rust")
                .trim_start_matches("```")
                .trim_end_matches("```")
                .trim()
                .to_string();
            if cleaned.contains("pub fn page()") && cleaned.contains("rsx!") {
                Some(format!("{cleaned}\n"))
            } else {
                None
            }
        })
    });

    handle.join().ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_case_conversions() {
        assert_eq!(to_pascal_case("user-card"), "UserCard");
        assert_eq!(to_pascal_case("stat_grid"), "StatGrid");
        assert_eq!(to_snake_case("UserCard"), "user_card");
        assert_eq!(to_snake_case("user-card"), "user_card");
        assert_eq!(to_title_case("users/[id]"), "Users Id");
    }

    #[test]
    fn test_scan_and_generate_artifacts() {
        let temp_dir =
            std::env::temp_dir().join(format!("yav_test_codegen_{}", std::process::id()));
        let routes_dir = temp_dir.join("src").join("routes");
        fs::create_dir_all(&routes_dir).unwrap();

        fs::write(routes_dir.join("page.rs"), "// index").unwrap();
        fs::write(
            routes_dir.join("about.rs"),
            "#[server(\"/_actions/contact\")]\npub async fn submit_contact() {}\n",
        )
        .unwrap();

        let patterns = scan_route_patterns(&temp_dir);
        assert!(patterns.contains(&"/".to_string()));
        assert!(patterns.contains(&"/about".to_string()));

        let ts_path = temp_dir.join("types.d.ts");
        generate_typescript(&temp_dir, Some(ts_path.to_str().unwrap().to_string())).unwrap();
        let ts_content = fs::read_to_string(&ts_path).unwrap();
        assert!(ts_content.contains("export type YavRoute ="));
        assert!(ts_content.contains("\"/\""));
        assert!(ts_content.contains("\"/about\""));
        assert!(ts_content.contains("\"submit_contact\": \"/_actions/contact\""));

        let api_path = temp_dir.join("openapi.json");
        generate_openapi(&temp_dir, Some(api_path.to_str().unwrap().to_string())).unwrap();
        let api_content = fs::read_to_string(&api_path).unwrap();
        assert!(api_content.contains("\"openapi\": \"3.1.0\""));
        assert!(api_content.contains("\"/about\""));
        assert!(api_content.contains("\"/_actions/contact\""));
        assert!(api_content.contains("\"server_post_submit_contact\""));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
