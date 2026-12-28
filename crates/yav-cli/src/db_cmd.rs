//! Database migrations and scaffolding CLI command.
//!
//! Provides SQL migration file management, timestamped migration generation,
//! and database connection initialization for SQLite and PostgreSQL.

use clap::Subcommand;
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Subcommands for `yav db`.
#[derive(Subcommand, Debug, Clone)]
pub enum DbAction {
    /// Initialize migrations directory and .env configuration
    Init,
    /// Create a new timestamped SQL migration file
    New { name: String },
    /// List available migrations and their status
    Status,
    /// Apply all pending SQL migrations and record checksums in the journal
    Migrate,
    /// Rollback the most recently applied SQL migration(s)
    Rollback {
        /// Number of applied migrations to roll back
        #[arg(short, long, default_value_t = 1)]
        steps: usize,
    },
    /// Run or scaffold database seed data (`migrations/seed.sql`)
    Seed,
    /// Generate a SQL migration diff by scanning #[derive(Model)] structs in src/
    Diff,
}

/// Executes the database CLI commands.
pub fn run(action: &DbAction) -> Result<(), Box<dyn std::error::Error>> {
    let migrations_dir = Path::new("migrations");

    match action {
        DbAction::Init => {
            if !migrations_dir.exists() {
                fs::create_dir_all(migrations_dir)?;
                println!("  created migrations/");
            }

            // Create sample initial migration if empty
            let init_file = migrations_dir.join("0001_initial_schema.sql");
            if !init_file.exists() {
                let init_sql = r#"-- Initial Database Migration
-- Up
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    email TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

-- Down
DROP TABLE IF EXISTS users;
"#;
                fs::write(&init_file, init_sql)?;
                println!("  created {}", init_file.display());
            }

            // Create .env if missing
            let env_path = Path::new(".env");
            if !env_path.exists() {
                let env_content = "DATABASE_URL=sqlite:app.db\n";
                fs::write(env_path, env_content)?;
                println!("  created .env with DATABASE_URL=sqlite:app.db");
            }

            println!("\n✨ Database scaffolding initialized successfully!");
        }

        DbAction::New { name } => {
            if !migrations_dir.exists() {
                fs::create_dir_all(migrations_dir)?;
            }

            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);

            let clean_name = name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>();

            let filename = format!("{timestamp}_{clean_name}.sql");
            let file_path = migrations_dir.join(&filename);

            let template = format!(
                r#"-- Migration: {name}
-- Timestamp: {timestamp}

-- Up
-- Write your forward schema changes here:


-- Down
-- Write rollback instructions here:

"#
            );

            fs::write(&file_path, template)?;
            println!("  created migration: {}", file_path.display());
            println!("✨ Edit your migration file and apply with your preferred SQL runner.");
        }

        DbAction::Diff => {
            let src_dir = Path::new("src");
            #[cfg(feature = "sqlite")]
            let live_sqlite = sqlite_connect_url_from_env();
            #[cfg(not(feature = "sqlite"))]
            let live_sqlite: Option<String> = None;

            match generate_model_diff_sql_with_context(
                src_dir,
                Some(migrations_dir),
                live_sqlite.as_deref(),
            )? {
                Some(sql) => {
                    if !migrations_dir.exists() {
                        fs::create_dir_all(migrations_dir)?;
                    }
                    let timestamp = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let file_path = migrations_dir.join(format!("{timestamp}_sync_models.sql"));
                    fs::write(&file_path, sql)?;
                    println!("  created model diff migration: {}", file_path.display());
                    println!("✨ Review and run `yav db migrate` to apply.");
                }
                None => {
                    println!(
                        "ℹ️  Schema in migrations/ matches #[derive(Model)] structs in src/ (nothing to diff)."
                    );
                }
            }
        }

        DbAction::Status => {
            if !migrations_dir.exists() {
                if crate::output::is_json_mode() {
                    return crate::output::print_json(&serde_json::json!({
                        "migrations_dir_exists": false,
                        "migrations": [],
                    }));
                }
                println!("⚠️  No migrations/ directory found. Run `yav db init` first.");
                return Ok(());
            }

            let migrator = yav_server::db::Migrator::new(migrations_dir);
            let statuses = run_migrator_status(&migrator)?;
            if crate::output::is_json_mode() {
                let items: Vec<_> = statuses
                    .iter()
                    .map(|st| {
                        serde_json::json!({
                            "version": st.version,
                            "applied": st.applied,
                            "checksum_valid": st.checksum_valid,
                        })
                    })
                    .collect();
                return crate::output::print_json(&serde_json::json!({
                    "migrations_dir_exists": true,
                    "count": items.len(),
                    "migrations": items,
                }));
            }
            println!("Database Migrations ({} found):", statuses.len());
            for st in statuses {
                let badge = if st.applied {
                    if st.checksum_valid {
                        "✅ applied"
                    } else {
                        "⚠️ checksum mismatch"
                    }
                } else {
                    "⏳ pending"
                };
                println!("  • {} [{}]", st.version, badge);
            }
        }

        DbAction::Migrate => {
            if !migrations_dir.exists() {
                println!("⚠️  No migrations/ directory found. Run `yav db init` first.");
                return Ok(());
            }
            let migrator = yav_server::db::Migrator::new(migrations_dir);
            let applied = run_migrator_up(&migrator)?;
            if applied.is_empty() {
                println!("✨ Database is already up to date.");
            } else {
                for v in &applied {
                    println!("  ✅ Applied migration: {v}");
                }
                println!("✨ Applied {} migration(s) successfully.", applied.len());
            }
        }

        DbAction::Rollback { steps } => {
            let migrator = yav_server::db::Migrator::new(migrations_dir);
            let count = (*steps).max(1);
            let mut rolled = Vec::new();
            for _ in 0..count {
                match run_migrator_rollback(&migrator)? {
                    Some(v) => rolled.push(v),
                    None => break,
                }
            }
            if rolled.is_empty() {
                println!("ℹ️  No applied migrations to roll back.");
            } else {
                for v in &rolled {
                    println!("✨ Rolled back migration: {v}");
                }
            }
        }

        DbAction::Seed => {
            if !migrations_dir.exists() {
                fs::create_dir_all(migrations_dir)?;
            }
            let seed_path = migrations_dir.join("seed.sql");
            if !seed_path.exists() {
                fs::write(
                    &seed_path,
                    "-- Idempotent seed data for local development\nINSERT INTO users (email, name) VALUES ('admin@yav.rs', 'Admin') ON CONFLICT (email) DO NOTHING;\n",
                )?;
                println!("  created {}", seed_path.display());
            }

            // Actually execute the seed SQL against the configured database
            let seed_sql = fs::read_to_string(&seed_path)
                .map_err(|e| format!("Failed to read seed file: {e}"))?;
            match execute_sql_against_database(&seed_sql) {
                Ok(()) => println!("🌱 Seed data applied from {}", seed_path.display()),
                Err(e) => {
                    eprintln!("✗ Failed to execute seed SQL: {e}");
                    eprintln!(
                        "  Seed file is available at {}. Run it manually with your SQL client.",
                        seed_path.display()
                    );
                    return Err(e.into());
                }
            }
        }
    }

    Ok(())
}

fn strip_dotenv_comment(val: &str) -> String {
    let s = val.trim();
    if let Some(first) = s.chars().next() {
        if first == '"' || first == '\'' {
            if let Some(end) = s[first.len_utf8()..].find(first) {
                return s[first.len_utf8()..first.len_utf8() + end].to_string();
            }
        }
    }
    s.split('#').next().unwrap_or(s).trim().to_string()
}

fn read_database_url() -> Option<String> {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        if !url.trim().is_empty() {
            return Some(url.trim().to_string());
        }
    }
    if let Ok(content) = fs::read_to_string(".env") {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                continue;
            }
            let normalized = trimmed.strip_prefix("export ").unwrap_or(trimmed).trim();
            if let Some(rest) = normalized.strip_prefix("DATABASE_URL=") {
                let clean = strip_dotenv_comment(rest);
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn run_migrator_status(
    migrator: &yav_server::db::Migrator,
) -> Result<Vec<yav_server::db::MigrationStatus>, String> {
    #[cfg(feature = "sqlite")]
    if let Some(sqlite_url) = sqlite_connect_url_from_env() {
        let url = prepare_sqlite_file_for_url(&sqlite_url)?;
        let adapter = yav_server::roadmap::persistence::SqliteDatabaseAdapter::connect(&url)?;
        return migrator.status_with_adapter(&adapter);
    }

    #[cfg(feature = "postgres")]
    if let Some(pg_url) = postgres_connect_url_from_env() {
        let adapter = yav_server::roadmap::persistence::PostgresDatabaseAdapter::connect(&pg_url)?;
        return migrator.status_with_adapter(&adapter);
    }

    migrator.status()
}

fn run_migrator_up(migrator: &yav_server::db::Migrator) -> Result<Vec<String>, String> {
    #[cfg(feature = "sqlite")]
    if let Some(sqlite_url) = sqlite_connect_url_from_env() {
        let url = prepare_sqlite_file_for_url(&sqlite_url)?;
        let adapter = yav_server::roadmap::persistence::SqliteDatabaseAdapter::connect(&url)?;
        return migrator.apply_all_with_db_journal(&adapter);
    }

    #[cfg(feature = "postgres")]
    if let Some(pg_url) = postgres_connect_url_from_env() {
        let adapter = yav_server::roadmap::persistence::PostgresDatabaseAdapter::connect(&pg_url)?;
        return migrator.apply_all_with_db_journal(&adapter);
    }

    migrator.migrate_up_with(|sql| {
        println!("  → Migrating SQL ({} bytes)", sql.len());
        execute_sql_against_database(sql)
    })
}

fn run_migrator_rollback(migrator: &yav_server::db::Migrator) -> Result<Option<String>, String> {
    #[cfg(feature = "sqlite")]
    if let Some(sqlite_url) = sqlite_connect_url_from_env() {
        let url = prepare_sqlite_file_for_url(&sqlite_url)?;
        let adapter = yav_server::roadmap::persistence::SqliteDatabaseAdapter::connect(&url)?;
        return migrator.rollback_last_with_db_journal(&adapter);
    }

    #[cfg(feature = "postgres")]
    if let Some(pg_url) = postgres_connect_url_from_env() {
        let adapter = yav_server::roadmap::persistence::PostgresDatabaseAdapter::connect(&pg_url)?;
        return migrator.rollback_last_with_db_journal(&adapter);
    }

    migrator.rollback_last_with(|sql| {
        println!("  ↩ Rolling back SQL ({} bytes)", sql.len());
        execute_sql_against_database(sql)
    })
}

#[cfg(feature = "postgres")]
fn postgres_connect_url_from_env() -> Option<String> {
    let url = read_database_url()?;
    if url.starts_with("postgres://") || url.starts_with("postgresql://") {
        Some(url)
    } else {
        None
    }
}

#[cfg(feature = "sqlite")]
fn sqlite_connect_url_from_env() -> Option<String> {
    let url = read_database_url()?;
    if is_sqlite_url(&url) {
        Some(url)
    } else {
        None
    }
}

fn is_sqlite_url(db_url: &str) -> bool {
    db_url.starts_with("sqlite:") || db_url.ends_with(".db") || db_url.ends_with(".sqlite")
}

fn percent_decode_db_component(input: &str) -> String {
    yav_core::url_util::percent_decode_literal_plus_lossy(input)
}

fn redact_db_url(url: &str) -> String {
    if let Some((scheme, rest)) = url.split_once("://") {
        if let Some((_, host)) = rest.rsplit_once('@') {
            return format!("{scheme}://***@{host}");
        }
    }
    url.split('?').next().unwrap_or(url).to_string()
}

fn sqlite_url_to_fs_path(db_url: &str) -> String {
    let stripped = if let Some(rest) = db_url.strip_prefix("sqlite:///") {
        // Distinguish Windows drive-letter URIs (`sqlite:///C:/...`) from Unix absolute paths (`sqlite:///var/...`).
        if rest.len() >= 2 && rest.as_bytes()[1] == b':' {
            rest
        } else {
            &db_url["sqlite://".len()..]
        }
    } else {
        db_url
            .strip_prefix("sqlite://")
            .or_else(|| db_url.strip_prefix("sqlite:"))
            .unwrap_or(db_url)
    };
    let no_query = stripped.split('?').next().unwrap_or("");
    percent_decode_db_component(no_query)
}

#[cfg(feature = "sqlite")]
fn prepare_sqlite_file_for_url(db_url: &str) -> Result<String, String> {
    let raw_path = sqlite_url_to_fs_path(db_url);
    if raw_path != ":memory:" && !raw_path.is_empty() {
        let path = Path::new(&raw_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create SQLite directory: {e}"))?;
            }
        }
        if !path.exists() {
            fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(path)
                .map_err(|e| {
                    format!("Failed to create SQLite database '{}': {e}", path.display())
                })?;
        }
        let normalized = path.to_string_lossy().replace('\\', "/");
        if normalized.starts_with('/') {
            Ok(format!("sqlite://{normalized}"))
        } else if normalized.len() >= 2 && normalized.as_bytes()[1] == b':' {
            Ok(format!("sqlite:///{normalized}"))
        } else {
            Ok(format!("sqlite://{normalized}"))
        }
    } else {
        Ok("sqlite::memory:".to_string())
    }
}

fn execute_sql_against_database(sql: &str) -> Result<(), String> {
    let Some(db_url) = read_database_url() else {
        return Err(
            "DATABASE_URL is not set. Configure it in .env or as an environment variable to run migrations."
                .to_string(),
        );
    };

    if is_sqlite_url(&db_url) {
        #[cfg(feature = "sqlite")]
        {
            use yav_server::adapters::DatabaseAdapter;
            let url = prepare_sqlite_file_for_url(&db_url)?;
            let adapter = yav_server::roadmap::persistence::SqliteDatabaseAdapter::connect(&url)?;
            for stmt in yav_server::roadmap::persistence::split_sql_statements(sql) {
                adapter.execute(&stmt, &[])?;
            }
            println!("  🎯 Executed SQL natively via SQLite adapter");
            Ok(())
        }
        #[cfg(not(feature = "sqlite"))]
        {
            let db_path = sqlite_url_to_fs_path(&db_url);
            let mut child = std::process::Command::new("sqlite3")
                .arg(&db_path)
                .stdin(std::process::Stdio::piped())
                .spawn()
                .map_err(|_| {
                    "sqlite3 binary not found in PATH. Enable `sqlite` feature or install sqlite3."
                        .to_string()
                })?;
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                stdin
                    .write_all(sql.as_bytes())
                    .map_err(|e| format!("Failed to write SQL to sqlite3 stdin: {e}"))?;
            }
            let status = child
                .wait()
                .map_err(|e| format!("Failed waiting for sqlite3: {e}"))?;
            if status.success() {
                println!("  🎯 Executed SQL via sqlite3 on '{db_path}'");
                Ok(())
            } else {
                Err(format!(
                    "sqlite3 returned non-zero exit code: {:?}",
                    status.code()
                ))
            }
        }
    } else if db_url.starts_with("postgres://") || db_url.starts_with("postgresql://") {
        #[cfg(feature = "postgres")]
        {
            use yav_server::adapters::DatabaseAdapter;
            let adapter =
                yav_server::roadmap::persistence::PostgresDatabaseAdapter::connect(&db_url)?;
            for stmt in yav_server::roadmap::persistence::split_sql_statements(sql) {
                adapter.execute(&stmt, &[])?;
            }
            println!("  🎯 Executed SQL natively via PostgreSQL adapter");
            Ok(())
        }
        #[cfg(not(feature = "postgres"))]
        {
            let mut cmd = std::process::Command::new("psql");
            // Strip embedded credentials from argv so `ps` cannot expose DB passwords.
            if let Some((scheme_rest, host_part)) = db_url.split_once("://") {
                if let Some((userinfo, authority_and_db)) = host_part.rsplit_once('@') {
                    if let Some((user, pass)) = userinfo.split_once(':') {
                        cmd.env("PGUSER", percent_decode_db_component(user));
                        cmd.env("PGPASSWORD", percent_decode_db_component(pass));
                    } else {
                        cmd.env("PGUSER", percent_decode_db_component(userinfo));
                    }
                    cmd.arg(format!("{scheme_rest}://{authority_and_db}"));
                } else {
                    cmd.arg(&db_url);
                }
            } else {
                cmd.arg(&db_url);
            }
            let mut child = cmd
                .args(["-v", "ON_ERROR_STOP=1", "-f", "-"])
                .stdin(std::process::Stdio::piped())
                .spawn()
                .map_err(|_| {
                    "psql binary not found in PATH. Enable `postgres` feature or install PostgreSQL client tools."
                        .to_string()
                })?;
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                stdin
                    .write_all(sql.as_bytes())
                    .map_err(|e| format!("Failed to write SQL to psql stdin: {e}"))?;
            }
            let status = child
                .wait()
                .map_err(|e| format!("Failed waiting for psql: {e}"))?;
            if status.success() {
                println!("  🎯 Executed SQL via psql on database");
                Ok(())
            } else {
                Err(format!(
                    "psql returned non-zero exit code: {:?}",
                    status.code()
                ))
            }
        }
    } else {
        Err(format!(
            "Unsupported DATABASE_URL format: '{}'. Supported formats: sqlite:path, postgres://..., postgresql://...",
            redact_db_url(&db_url)
        ))
    }
}

fn collect_rs_files_recursive(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files_recursive(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn model_snake_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn model_pluralize(s: &str) -> String {
    if s.ends_with('s') || s.ends_with('x') || s.ends_with('z') {
        format!("{s}es")
    } else if s.ends_with('y') && !s.ends_with("ey") && !s.ends_with("ay") && !s.ends_with("oy") {
        format!("{}ies", &s[..s.len() - 1])
    } else {
        format!("{s}s")
    }
}

fn sql_type_from_syn_type(ty: &syn::Type) -> (bool, &'static str) {
    if let syn::Type::Path(tp) = ty {
        if let Some(seg) = tp.path.segments.last() {
            let ident = seg.ident.to_string();
            if ident == "Option" {
                if let syn::PathArguments::AngleBracketed(args) = &seg.arguments {
                    if let Some(syn::GenericArgument::Type(inner)) = args.args.first() {
                        let (_, inner_sql) = sql_type_from_syn_type(inner);
                        return (true, inner_sql);
                    }
                }
                return (true, "TEXT");
            }
            let sql_ty = match ident.as_str() {
                "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" => {
                    "INTEGER"
                }
                "f32" | "f64" => "REAL",
                "bool" => "BOOLEAN",
                _ => "TEXT",
            };
            return (false, sql_ty);
        }
    }
    (false, "TEXT")
}

struct ParsedModelColumn {
    name: String,
    sql_ty: &'static str,
    nullable: bool,
    is_pk: bool,
    is_unique: bool,
    belongs_to_table: Option<String>,
}

fn has_derive_model(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("derive") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "Model")
            {
                found = true;
            }
            Ok(())
        });
        found
    })
}

fn parse_struct_model_schema(st: &syn::ItemStruct) -> Option<(String, Vec<ParsedModelColumn>)> {
    if !has_derive_model(&st.attrs) {
        return None;
    }

    let mut table_name = model_pluralize(&model_snake_case(&st.ident.to_string()));
    let mut primary_key = "id".to_string();

    for attr in &st.attrs {
        if attr.path().is_ident("table") {
            if let Ok(lit) = attr.parse_args::<syn::LitStr>() {
                table_name = lit.value();
            }
        } else if attr.path().is_ident("model") {
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("table") {
                    let _eq: syn::Token![=] = meta.input.parse()?;
                    let lit: syn::LitStr = meta.input.parse()?;
                    table_name = lit.value();
                } else if meta.path.is_ident("primary_key") {
                    let _eq: syn::Token![=] = meta.input.parse()?;
                    let lit: syn::LitStr = meta.input.parse()?;
                    primary_key = lit.value();
                }
                Ok(())
            });
        }
    }

    let syn::Fields::Named(ref named) = st.fields else {
        return None;
    };

    let mut cols = Vec::new();
    for field in &named.named {
        let Some(ident) = field.ident.as_ref() else {
            continue;
        };
        let mut col_name = ident.to_string();
        let mut skip = false;
        let mut unique = false;
        let mut belongs_to_table = None;

        for attr in &field.attrs {
            if attr.path().is_ident("model") {
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("skip") {
                        skip = true;
                    } else if meta.path.is_ident("unique") {
                        unique = true;
                    } else if meta.path.is_ident("column") {
                        let _eq: syn::Token![=] = meta.input.parse()?;
                        let lit: syn::LitStr = meta.input.parse()?;
                        col_name = lit.value();
                    } else if meta.path.is_ident("belongs_to") {
                        let _eq: syn::Token![=] = meta.input.parse()?;
                        let lit: syn::LitStr = meta.input.parse()?;
                        belongs_to_table = Some(model_pluralize(&model_snake_case(&lit.value())));
                    }
                    Ok(())
                });
            }
        }
        if skip {
            continue;
        }

        let (nullable, sql_ty) = sql_type_from_syn_type(&field.ty);
        let is_pk = col_name == primary_key;
        cols.push(ParsedModelColumn {
            name: col_name,
            sql_ty,
            nullable,
            is_pk,
            is_unique: unique,
            belongs_to_table,
        });
    }

    if cols.is_empty() {
        None
    } else {
        Some((table_name, cols))
    }
}

fn split_top_level_commas(body: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut in_single = false;
    let mut chars = body.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if in_single {
            if ch == '\'' {
                if chars.peek().is_some_and(|(_, c)| *c == '\'') {
                    let _ = chars.next();
                } else {
                    in_single = false;
                }
            }
            continue;
        }
        match ch {
            '\'' => in_single = true,
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(body[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = body[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn collect_existing_schema(
    migrations_dir: &Path,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    use std::collections::{HashMap, HashSet};
    let mut schema: HashMap<String, HashSet<String>> = HashMap::new();
    let Ok(entries) = fs::read_dir(migrations_dir) else {
        return schema;
    };
    let mut sql_files: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("sql"))
        .collect();
    sql_files.sort();

    for path in sql_files {
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let up_section = content.split("-- Down").next().unwrap_or(&content);
        for stmt in yav_server::roadmap::persistence::split_sql_statements(up_section) {
            let trimmed = stmt.trim();
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("create table") {
                if let Some(open_paren) = trimmed.find('(') {
                    let header = trimmed[..open_paren].trim();
                    let table = header
                        .split_whitespace()
                        .last()
                        .unwrap_or("")
                        .trim_matches(|c| c == '"' || c == '`')
                        .to_ascii_lowercase();
                    if let Some(close_paren) = trimmed.rfind(')') {
                        let body = &trimmed[open_paren + 1..close_paren];
                        let entry = schema.entry(table).or_default();
                        for col_part in split_top_level_commas(body) {
                            if let Some(first_tok) = col_part.split_whitespace().next() {
                                let clean = first_tok
                                    .trim_matches(|c| c == '"' || c == '`')
                                    .to_ascii_lowercase();
                                if !matches!(
                                    clean.as_str(),
                                    "primary" | "unique" | "foreign" | "constraint" | "check"
                                ) && !clean.is_empty()
                                {
                                    entry.insert(clean);
                                }
                            }
                        }
                    }
                }
            } else if lower.starts_with("alter table") {
                let tokens: Vec<&str> = trimmed.split_whitespace().collect();
                if tokens.len() >= 5 && tokens[3].eq_ignore_ascii_case("add") {
                    let table = tokens[2]
                        .trim_matches(|c| c == '"' || c == '`')
                        .to_ascii_lowercase();
                    let col_idx = if tokens
                        .get(4)
                        .is_some_and(|t| t.eq_ignore_ascii_case("column"))
                    {
                        5
                    } else {
                        4
                    };
                    if let Some(col_tok) = tokens.get(col_idx) {
                        let col = col_tok
                            .trim_matches(|c| c == '"' || c == '`')
                            .to_ascii_lowercase();
                        schema.entry(table).or_default().insert(col);
                    }
                }
            }
        }
    }

    schema
}

#[cfg(feature = "sqlite")]
fn introspect_live_sqlite_schema(
    db_url: &str,
    schema: &mut std::collections::HashMap<String, std::collections::HashSet<String>>,
) {
    use yav_server::adapters::DatabaseAdapter;

    let raw_path = sqlite_url_to_fs_path(db_url);
    if raw_path != ":memory:" && !Path::new(&raw_path).is_file() {
        return;
    }

    let Ok(url) = prepare_sqlite_file_for_url(db_url) else {
        return;
    };
    let Ok(adapter) = yav_server::roadmap::persistence::SqliteDatabaseAdapter::connect(&url) else {
        return;
    };
    let Ok(tables) = adapter.query_rows(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_yav_%'",
        &[],
    ) else {
        return;
    };

    for row in tables {
        let Some(table) = row.get("name").cloned() else {
            continue;
        };
        if !table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let Ok(cols) = adapter.query_rows(&format!("PRAGMA table_info({table})"), &[]) else {
            continue;
        };
        let entry = schema.entry(table.to_ascii_lowercase()).or_default();
        for col_row in cols {
            if let Some(col_name) = col_row.get("name") {
                entry.insert(col_name.to_ascii_lowercase());
            }
        }
    }
}

/// Scans `src_dir` for `#[derive(Model)]` structs using `syn`, compares against
/// existing `migrations/` and optional live SQLite database introspection, and
/// emits incremental `CREATE TABLE`, `ALTER TABLE`, `INDEX`, `FOREIGN KEY`,
/// and orphan-column advisory notes.
pub fn generate_model_diff_sql_with_context(
    src_dir: &Path,
    migrations_dir: Option<&Path>,
    live_sqlite_url: Option<&str>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    if !src_dir.exists() {
        return Ok(None);
    }

    let mut files = Vec::new();
    collect_rs_files_recursive(src_dir, &mut files);
    files.sort();

    let mut known_schema = migrations_dir
        .filter(|d| d.exists())
        .map(collect_existing_schema)
        .unwrap_or_default();

    #[cfg(feature = "sqlite")]
    if let Some(url) = live_sqlite_url {
        introspect_live_sqlite_schema(url, &mut known_schema);
    }
    #[cfg(not(feature = "sqlite"))]
    let _ = live_sqlite_url;

    let mut up_statements = Vec::new();
    let mut down_statements = Vec::new();
    let mut notes = Vec::new();

    for file in files {
        let content = fs::read_to_string(&file)?;
        let Ok(parsed) = syn::parse_file(&content) else {
            continue;
        };
        for item in &parsed.items {
            if let syn::Item::Struct(st) = item {
                let Some((table, cols)) = parse_struct_model_schema(st) else {
                    continue;
                };
                let table_key = table.to_ascii_lowercase();
                if let Some(existing_cols) = known_schema.get(&table_key) {
                    let model_col_names: std::collections::HashSet<String> =
                        cols.iter().map(|c| c.name.to_ascii_lowercase()).collect();
                    for existing_col in existing_cols {
                        if !model_col_names.contains(existing_col) {
                            notes.push(format!(
                                "-- NOTE: column '{table}.{existing_col}' exists in DB/migrations but is missing from #[derive(Model)] (manual DROP/RENAME if intended)."
                            ));
                        }
                    }
                    for col in &cols {
                        if !existing_cols.contains(&col.name.to_ascii_lowercase()) {
                            let default_clause = match col.sql_ty {
                                "INTEGER" => " DEFAULT 0",
                                "REAL" => " DEFAULT 0.0",
                                "BOOLEAN" => " DEFAULT FALSE",
                                _ => " DEFAULT ''",
                            };
                            let suffix = if col.nullable { "" } else { default_clause };
                            up_statements.push(format!(
                                "ALTER TABLE {table} ADD COLUMN {} {}{suffix};",
                                col.name, col.sql_ty
                            ));
                            if col.is_unique {
                                up_statements.push(format!(
                                    "CREATE UNIQUE INDEX IF NOT EXISTS idx_{table}_{} ON {table} ({});",
                                    col.name, col.name
                                ));
                            } else if col.belongs_to_table.is_some() {
                                up_statements.push(format!(
                                    "CREATE INDEX IF NOT EXISTS idx_{table}_{} ON {table} ({});",
                                    col.name, col.name
                                ));
                            }
                        }
                    }
                } else {
                    let mut ddl_lines: Vec<String> = cols
                        .iter()
                        .map(|c| {
                            if c.is_pk {
                                format!("    {} {} PRIMARY KEY", c.name, c.sql_ty)
                            } else if c.is_unique && c.nullable {
                                format!("    {} {} UNIQUE", c.name, c.sql_ty)
                            } else if c.is_unique {
                                format!("    {} {} NOT NULL UNIQUE", c.name, c.sql_ty)
                            } else if c.nullable {
                                format!("    {} {}", c.name, c.sql_ty)
                            } else {
                                format!("    {} {} NOT NULL", c.name, c.sql_ty)
                            }
                        })
                        .collect();
                    for c in &cols {
                        if let Some(ref target_tbl) = c.belongs_to_table {
                            ddl_lines.push(format!(
                                "    FOREIGN KEY ({}) REFERENCES {target_tbl}(id)",
                                c.name
                            ));
                        }
                    }
                    up_statements.push(format!(
                        "CREATE TABLE IF NOT EXISTS {table} (\n{}\n);",
                        ddl_lines.join(",\n")
                    ));
                    for c in &cols {
                        if c.is_unique && !c.is_pk {
                            up_statements.push(format!(
                                "CREATE UNIQUE INDEX IF NOT EXISTS idx_{table}_{} ON {table} ({});",
                                c.name, c.name
                            ));
                        } else if c.belongs_to_table.is_some() {
                            up_statements.push(format!(
                                "CREATE INDEX IF NOT EXISTS idx_{table}_{} ON {table} ({});",
                                c.name, c.name
                            ));
                        }
                    }
                    down_statements.push(format!("DROP TABLE IF EXISTS {table};"));
                }
            }
        }
    }

    if up_statements.is_empty() && notes.is_empty() {
        return Ok(None);
    }

    down_statements.reverse();
    let down_block = if down_statements.is_empty() {
        "-- Manual rollback recommended for ALTER TABLE statements.".to_string()
    } else {
        down_statements.join("\n")
    };
    let notes_prefix = if notes.is_empty() {
        String::new()
    } else {
        format!("{}\n\n", notes.join("\n"))
    };
    Ok(Some(format!(
        "-- Auto-generated by `yav db diff`\n\n{notes_prefix}-- Up\n{}\n\n-- Down\n{down_block}\n",
        up_statements.join("\n\n")
    )))
}

#[cfg(test)]
/// Scans `src_dir` for `#[derive(Model)]` structs using `syn`, compares against
/// existing migrations in `migrations_dir` when supplied, and generates an
/// incremental `-- Up` / `-- Down` SQL migration script.
pub fn generate_model_diff_sql_with_migrations(
    src_dir: &Path,
    migrations_dir: Option<&Path>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    generate_model_diff_sql_with_context(src_dir, migrations_dir, None)
}

#[cfg(test)]
/// Scans `src_dir` for `#[derive(... Model ...)]` structs and generates a fresh
/// `-- Up` / `-- Down` SQL migration script.
pub fn generate_model_diff_sql(
    src_dir: &Path,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    generate_model_diff_sql_with_migrations(src_dir, None)
}

#[cfg(test)]
mod tests {
    use super::generate_model_diff_sql;
    use std::fs;

    #[test]
    fn test_clean_migration_name() {
        let name = "Add User Avatars & Roles";
        let clean = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect::<String>();
        assert_eq!(clean, "add_user_avatars___roles");
    }

    #[test]
    fn test_generate_model_diff_sql() {
        let dir = std::env::temp_dir().join(format!(
            "yav_db_diff_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("models.rs"),
            r#"
#[derive(Debug, Clone, Model)]
#[table("projects")]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub active: bool,
    pub budget: Option<f64>,
}
"#,
        )
        .unwrap();

        let sql = generate_model_diff_sql(&dir)
            .unwrap()
            .expect("should generate SQL");
        assert!(sql.contains("CREATE TABLE IF NOT EXISTS projects"));
        assert!(sql.contains("id INTEGER PRIMARY KEY"));
        assert!(sql.contains("name TEXT NOT NULL"));
        assert!(sql.contains("active BOOLEAN NOT NULL"));
        assert!(sql.contains("budget REAL"));
        assert!(sql.contains("DROP TABLE IF EXISTS projects;"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_generate_model_diff_incremental_alter_table() {
        let dir = std::env::temp_dir().join(format!(
            "yav_db_diff_inc_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let src_dir = dir.join("src");
        let mig_dir = dir.join("migrations");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&mig_dir).unwrap();

        fs::write(
            mig_dir.join("0001_init.sql"),
            "-- Up\nCREATE TABLE IF NOT EXISTS users (\n    id INTEGER PRIMARY KEY,\n    email TEXT NOT NULL\n);\n\n-- Down\nDROP TABLE IF EXISTS users;\n",
        )
        .unwrap();

        fs::write(
            src_dir.join("models.rs"),
            r#"
#[derive(Debug, Clone, Model)]
#[model(table = "users")]
pub struct User {
    pub id: i64,
    #[model(unique)]
    pub email: String,
    pub display_name: Option<String>,
    pub active: bool,
    #[model(skip)]
    pub ephemeral_cache: String,
}
"#,
        )
        .unwrap();

        let sql = super::generate_model_diff_sql_with_migrations(&src_dir, Some(&mig_dir))
            .unwrap()
            .expect("should emit ALTER TABLE statements");
        assert!(!sql.contains("CREATE TABLE IF NOT EXISTS users"));
        assert!(sql.contains("ALTER TABLE users ADD COLUMN display_name TEXT;"));
        assert!(sql.contains("ALTER TABLE users ADD COLUMN active BOOLEAN DEFAULT FALSE;"));
        assert!(!sql.contains("ephemeral_cache"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn test_native_sqlite_migrator_up_and_rollback() {
        use yav_server::adapters::DatabaseAdapter;

        let dir = std::env::temp_dir().join(format!(
            "yav_cli_sqlite_mig_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mig_dir = dir.join("migrations");
        let db_file = dir.join("app.db");
        fs::create_dir_all(&mig_dir).unwrap();
        fs::write(
            mig_dir.join("0001_items.sql"),
            "-- Up\nCREATE TABLE items (id INTEGER PRIMARY KEY, title TEXT NOT NULL);\n\n-- Down\nDROP TABLE items;\n",
        )
        .unwrap();

        let url =
            super::prepare_sqlite_file_for_url(&format!("sqlite:{}", db_file.display())).unwrap();
        let adapter =
            yav_server::roadmap::persistence::SqliteDatabaseAdapter::connect(&url).unwrap();
        let migrator = yav_server::db::Migrator::new(&mig_dir);

        let applied = migrator.apply_all_with(&adapter).unwrap();
        assert_eq!(applied.len(), 1);
        adapter
            .execute("INSERT INTO items (id, title) VALUES (1, 'hello')", &[])
            .unwrap();
        let rows = adapter.query_rows("SELECT title FROM items", &[]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("title").map(String::as_str), Some("hello"));

        let rolled = migrator.rollback_last_with_adapter(&adapter).unwrap();
        assert!(rolled.is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn test_diff_live_sqlite_introspection_and_fk_indexes() {
        use yav_server::adapters::DatabaseAdapter;

        let dir = std::env::temp_dir().join(format!(
            "yav_db_live_diff_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let src_dir = dir.join("src");
        let db_file = dir.join("live.db");
        fs::create_dir_all(&src_dir).unwrap();

        let db_url =
            super::prepare_sqlite_file_for_url(&format!("sqlite:{}", db_file.display())).unwrap();
        let adapter =
            yav_server::roadmap::persistence::SqliteDatabaseAdapter::connect(&db_url).unwrap();
        adapter
            .execute(
                "CREATE TABLE posts (id INTEGER PRIMARY KEY, legacy_col TEXT)",
                &[],
            )
            .unwrap();

        fs::write(
            src_dir.join("models.rs"),
            r#"
#[derive(Model)]
#[model(table = "posts")]
pub struct Post {
    pub id: i64,
    #[model(belongs_to = "User")]
    pub user_id: i64,
    #[model(unique)]
    pub slug: String,
}
"#,
        )
        .unwrap();

        let sql = super::generate_model_diff_sql_with_context(&src_dir, None, Some(&db_url))
            .unwrap()
            .expect("should produce live SQLite diff");
        assert!(sql.contains("ALTER TABLE posts ADD COLUMN user_id INTEGER DEFAULT 0;"));
        assert!(sql.contains("ALTER TABLE posts ADD COLUMN slug TEXT DEFAULT '';"));
        assert!(sql.contains("CREATE INDEX IF NOT EXISTS idx_posts_user_id ON posts (user_id);"));
        assert!(sql.contains("CREATE UNIQUE INDEX IF NOT EXISTS idx_posts_slug ON posts (slug);"));
        assert!(sql.contains("-- NOTE: column 'posts.legacy_col'"));
        let _ = fs::remove_dir_all(&dir);
    }
}
