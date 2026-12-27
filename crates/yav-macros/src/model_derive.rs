//! `#[derive(Model)]` procedural macro for lightweight ORM / Query Builder.
//!
//! Generates compile-time CRUD helpers, relation accessors, and a fluent query
//! builder for structs annotated with `#[derive(Model)]`.
//!
//! # Supported struct-level attributes
//!
//! - `#[model(table = "users")]` — override the SQL table name (default: snake_case pluralized)
//! - `#[model(primary_key = "id")]` — override the PK column (default: `id`)
//!
//! # Supported field-level attributes
//!
//! - `#[model(column = "email_address")]` — override the column name
//! - `#[model(has_many = "Post")]` — 1:N relation (generates `fn posts(&self)` returning a query)
//! - `#[model(belongs_to = "User")]` — N:1 relation (generates `fn user(&self)` returning a query)
//! - `#[model(many_to_many = "Tag", through = "post_tags")]` — M:N relation
//! - `#[model(skip)]` — skip this field in SQL mapping
//! - `#[model(unique)]` — mark column as unique (for schema generation)
//! - `#[model(default)]` — column has a DB default, omit from INSERT
//!
//! # Generated items
//!
//! For a struct `User`:
//!
//! - `impl User` with:
//!   - `fn table_name() -> &'static str`
//!   - `fn primary_key() -> &'static str`
//!   - `fn columns() -> &'static [&'static str]`
//!   - `fn find_by_id_query(id) -> String`
//!   - `fn insert_query(&self) -> (String, Vec<String>)`
//!   - `fn update_query(&self) -> (String, Vec<String>)`
//!   - `fn delete_query(&self) -> String`
//!   - `fn select() -> QueryBuilder`
//!   - relation accessors for has_many / belongs_to / many_to_many
//!
//! - `struct QueryBuilder` (generic, defined once in yav-server)
//!   is used via returned `QueryBuilder::new(table)` calls.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Result, Type};

/// Parsed config from struct-level `#[model(...)]` attributes.
struct ModelConfig {
    table_name: String,
    primary_key: String,
}

/// Parsed config from field-level `#[model(...)]` attributes.
struct FieldConfig {
    column_name: String,
    primary_key: bool,
    skip: bool,
    has_default: bool,
    unique: bool,
    has_many: Option<String>,
    belongs_to: Option<String>,
    many_to_many: Option<(String, String)>, // (target_model, through_table)
}

/// A processed model field.
struct ModelField {
    ident: Ident,
    _ty: Type,
    config: FieldConfig,
}

fn snake_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn naive_pluralize(s: &str) -> String {
    if s.ends_with('s') || s.ends_with('x') || s.ends_with('z') {
        format!("{s}es")
    } else if s.ends_with('y') && !s.ends_with("ey") && !s.ends_with("ay") && !s.ends_with("oy") {
        format!("{}ies", &s[..s.len() - 1])
    } else {
        format!("{s}s")
    }
}

fn rust_type_to_sql(ty: &Type) -> &'static str {
    if let Type::Path(tp) = ty {
        if let Some(seg) = tp.path.segments.last() {
            let ident = seg.ident.to_string();
            if ident == "Option" {
                if let syn::PathArguments::AngleBracketed(args) = &seg.arguments {
                    if let Some(syn::GenericArgument::Type(inner)) = args.args.first() {
                        return rust_type_to_sql(inner);
                    }
                }
                return "TEXT";
            }
            return match ident.as_str() {
                "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" => {
                    "INTEGER"
                }
                "f32" | "f64" => "REAL",
                "bool" => "BOOLEAN",
                _ => "TEXT",
            };
        }
    }
    "TEXT"
}

fn validate_sql_ident_compile(ident: &str, span: proc_macro2::Span) -> Result<()> {
    let valid = !ident.is_empty()
        && ident
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()));
    if valid {
        Ok(())
    } else {
        Err(syn::Error::new(
            span,
            format!("Invalid SQL identifier '{ident}': expected [A-Za-z_][A-Za-z0-9_]*"),
        ))
    }
}

fn parse_struct_attrs(input: &DeriveInput) -> Result<ModelConfig> {
    let default_table = naive_pluralize(&snake_case(&input.ident.to_string()));
    let mut table_name = default_table;
    let mut primary_key = "id".to_string();

    for attr in &input.attrs {
        if !attr.path().is_ident("model") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("table") {
                let _eq: syn::Token![=] = meta.input.parse()?;
                let lit: LitStr = meta.input.parse()?;
                let v = lit.value();
                validate_sql_ident_compile(&v, lit.span())?;
                table_name = v;
                Ok(())
            } else if meta.path.is_ident("primary_key") {
                let _eq: syn::Token![=] = meta.input.parse()?;
                let lit: LitStr = meta.input.parse()?;
                let v = lit.value();
                validate_sql_ident_compile(&v, lit.span())?;
                primary_key = v;
                Ok(())
            } else {
                Err(meta.error("Unknown #[model(...)] struct attribute"))
            }
        })?;
    }

    Ok(ModelConfig {
        table_name,
        primary_key,
    })
}

fn parse_field_attrs(field: &syn::Field) -> Result<FieldConfig> {
    let default_col = field
        .ident
        .as_ref()
        .map(|i| i.to_string())
        .unwrap_or_default();

    let mut config = FieldConfig {
        column_name: default_col,
        primary_key: false,
        skip: false,
        has_default: false,
        unique: false,
        has_many: None,
        belongs_to: None,
        many_to_many: None,
    };

    for attr in &field.attrs {
        if !attr.path().is_ident("model") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("column") {
                let _eq: syn::Token![=] = meta.input.parse()?;
                let lit: LitStr = meta.input.parse()?;
                let v = lit.value();
                validate_sql_ident_compile(&v, lit.span())?;
                config.column_name = v;
                Ok(())
            } else if meta.path.is_ident("primary_key") {
                config.primary_key = true;
                Ok(())
            } else if meta.path.is_ident("skip") {
                config.skip = true;
                Ok(())
            } else if meta.path.is_ident("default") {
                config.has_default = true;
                Ok(())
            } else if meta.path.is_ident("unique") {
                config.unique = true;
                Ok(())
            } else if meta.path.is_ident("has_many") {
                let _eq: syn::Token![=] = meta.input.parse()?;
                let lit: LitStr = meta.input.parse()?;
                config.has_many = Some(lit.value());
                config.skip = true;
                Ok(())
            } else if meta.path.is_ident("belongs_to") {
                let _eq: syn::Token![=] = meta.input.parse()?;
                let lit: LitStr = meta.input.parse()?;
                config.belongs_to = Some(lit.value());
                Ok(())
            } else if meta.path.is_ident("many_to_many") {
                let _eq: syn::Token![=] = meta.input.parse()?;
                let lit: LitStr = meta.input.parse()?;
                config.many_to_many = Some((lit.value(), String::new()));
                config.skip = true;
                Ok(())
            } else if meta.path.is_ident("through") {
                let _eq: syn::Token![=] = meta.input.parse()?;
                let lit: LitStr = meta.input.parse()?;
                let v = lit.value();
                validate_sql_ident_compile(&v, lit.span())?;
                if let Some((_, ref mut through)) = config.many_to_many {
                    *through = v;
                    Ok(())
                } else {
                    Err(meta.error("`through` requires `many_to_many` before it"))
                }
            } else {
                Err(meta.error("Unknown #[model(...)] field attribute"))
            }
        })?;
    }

    Ok(config)
}

pub fn derive_model_impl(input: DeriveInput) -> Result<TokenStream> {
    let struct_name = &input.ident;

    let fields = match &input.data {
        Data::Struct(ds) => match &ds.fields {
            Fields::Named(named) => &named.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    struct_name,
                    "Model derive only supports structs with named fields",
                ))
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                struct_name,
                "Model derive only supports structs",
            ))
        }
    };

    let mut model_config = parse_struct_attrs(&input)?;
    let table_name = &model_config.table_name;

    let mut model_fields: Vec<ModelField> = Vec::new();
    let mut field_pk: Option<String> = None;
    for field in fields {
        let ident = field.ident.clone().ok_or_else(|| {
            syn::Error::new_spanned(field, "Model derive requires named struct fields")
        })?;
        let config = parse_field_attrs(field)?;
        if config.primary_key {
            if field_pk.is_some() {
                return Err(syn::Error::new_spanned(
                    field,
                    "Only one field may be marked with #[model(primary_key)]",
                ));
            }
            field_pk = Some(config.column_name.clone());
        }
        model_fields.push(ModelField {
            ident,
            _ty: field.ty.clone(),
            config,
        });
    }
    if let Some(pk_col) = field_pk {
        model_config.primary_key = pk_col;
    }
    let pk = &model_config.primary_key;

    // --- Collect SQL columns (non-skipped) ---
    let sql_fields: Vec<&ModelField> = model_fields.iter().filter(|f| !f.config.skip).collect();
    let column_names: Vec<&str> = sql_fields
        .iter()
        .map(|f| f.config.column_name.as_str())
        .collect();
    let column_count = column_names.len();

    // --- Insert columns (skip those with default) ---
    let insert_fields: Vec<&ModelField> = sql_fields
        .iter()
        .filter(|f| !f.config.has_default && f.config.column_name != *pk)
        .copied()
        .collect();
    let insert_cols: Vec<&str> = insert_fields
        .iter()
        .map(|f| f.config.column_name.as_str())
        .collect();
    let insert_placeholders: Vec<String> =
        (1..=insert_cols.len()).map(|i| format!("${i}")).collect();
    let insert_field_idents: Vec<&Ident> = insert_fields.iter().map(|f| &f.ident).collect();

    // --- Update columns (skip PK and default) ---
    let update_fields: Vec<&ModelField> = sql_fields
        .iter()
        .filter(|f| f.config.column_name != *pk)
        .copied()
        .collect();
    let update_set_clauses: Vec<String> = update_fields
        .iter()
        .enumerate()
        .map(|(i, f)| format!("{} = ${}", f.config.column_name, i + 1))
        .collect();
    let update_field_idents: Vec<&Ident> = update_fields.iter().map(|f| &f.ident).collect();
    let update_pk_placeholder = format!("${}", update_fields.len() + 1);

    // Find PK field ident early so relation methods use the declared primary key.
    let pk_field = sql_fields
        .iter()
        .find(|f| f.config.column_name == *pk)
        .map(|f| &f.ident);
    let pk_ident = pk_field.cloned().unwrap_or_else(|| format_ident!("id"));

    let qb_ident = format_ident!("{}QueryBuilder", struct_name);

    // --- Build relation methods (query tuple + executable loader) ---
    let mut relation_methods = Vec::new();

    for field in &model_fields {
        if let Some(ref target) = field.config.has_many {
            let target_table = naive_pluralize(&snake_case(target));
            let fk_col = format!("{}_id", snake_case(&struct_name.to_string()));
            let method_name = format_ident!("{}", target_table);
            let load_method_name = format_ident!("load_{}", target_table);
            let eager_method_name = format_ident!("eager_load_{}", target_table);
            let query_str = format!("SELECT * FROM {target_table} WHERE {fk_col} = $1");
            relation_methods.push(quote! {
                /// Returns the SQL query for loading the has_many relation.
                pub fn #method_name(&self) -> (&'static str, ::std::string::String) {
                    (#query_str, self.#pk_ident.to_string())
                }
                /// Executes the has_many relation query against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter).
                pub fn #load_method_name(&self, db: &dyn ::yav::server::adapters::DatabaseAdapter) -> ::std::result::Result<::std::vec::Vec<::std::collections::HashMap<::std::string::String, ::std::string::String>>, ::std::string::String> {
                    let (sql, id_param) = self.#method_name();
                    db.query_rows(sql, &[id_param])
                }
                /// Eager-loads this `has_many` relation for a slice of parent records in batched
                /// `WHERE fk IN (...)` queries (chunked at 500 to stay below SQLite's parameter limit).
                pub fn #eager_method_name(
                    parents: &[Self],
                    db: &dyn ::yav::server::adapters::DatabaseAdapter,
                ) -> ::std::result::Result<
                    ::std::collections::HashMap<
                        ::std::string::String,
                        ::std::vec::Vec<::std::collections::HashMap<::std::string::String, ::std::string::String>>,
                    >,
                    ::std::string::String,
                > {
                    let mut grouped: ::std::collections::HashMap<
                        ::std::string::String,
                        ::std::vec::Vec<::std::collections::HashMap<::std::string::String, ::std::string::String>>,
                    > = ::std::collections::HashMap::new();
                    if parents.is_empty() {
                        return Ok(grouped);
                    }
                    for chunk in parents.chunks(500) {
                        let placeholders: ::std::vec::Vec<::std::string::String> =
                            (1..=chunk.len()).map(|i| format!("${i}")).collect();
                        let params: ::std::vec::Vec<::std::string::String> =
                            chunk.iter().map(|p| p.#pk_ident.to_string()).collect();
                        let sql = format!(
                            "SELECT * FROM {} WHERE {} IN ({})",
                            #target_table,
                            #fk_col,
                            placeholders.join(", ")
                        );
                        for row in db.query_rows(&sql, &params)? {
                            if let Some(fk_val) = row.get(#fk_col).cloned() {
                                grouped.entry(fk_val).or_default().push(row);
                            }
                        }
                    }
                    Ok(grouped)
                }
            });
        }
        if let Some(ref target) = field.config.belongs_to {
            let target_table = naive_pluralize(&snake_case(target));
            let method_name = format_ident!("{}", snake_case(target));
            let load_method_name = format_ident!("load_{}", snake_case(target));
            let fk_ident = &field.ident;
            let query_str = format!("SELECT * FROM {target_table} WHERE id = $1");
            relation_methods.push(quote! {
                /// Returns the SQL query for loading the belongs_to relation.
                pub fn #method_name(&self) -> (&'static str, ::std::string::String) {
                    (#query_str, self.#fk_ident.to_string())
                }
                /// Executes the belongs_to relation query against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter).
                pub fn #load_method_name(&self, db: &dyn ::yav::server::adapters::DatabaseAdapter) -> ::std::result::Result<::std::option::Option<::std::collections::HashMap<::std::string::String, ::std::string::String>>, ::std::string::String> {
                    let (sql, fk_param) = self.#method_name();
                    let mut rows = db.query_rows(sql, &[fk_param])?;
                    Ok(rows.drain(..).next())
                }
            });
        }
        if let Some((ref target, ref through)) = field.config.many_to_many {
            let target_table = naive_pluralize(&snake_case(target));
            let self_fk = format!("{}_id", snake_case(&struct_name.to_string()));
            let target_fk = format!("{}_id", snake_case(target));
            let through_table = if through.is_empty() {
                let mut names = [snake_case(&struct_name.to_string()), snake_case(target)];
                names.sort();
                format!("{}_{}", names[0], naive_pluralize(&names[1]))
            } else {
                through.clone()
            };
            let method_name = format_ident!("{}", target_table);
            let load_method_name = format_ident!("load_{}", target_table);
            let query_str = format!(
                "SELECT t.* FROM {target_table} t \
                 INNER JOIN {through_table} j ON j.{target_fk} = t.id \
                 WHERE j.{self_fk} = $1"
            );
            relation_methods.push(quote! {
                /// Returns the SQL query for loading the many_to_many relation.
                pub fn #method_name(&self) -> (&'static str, ::std::string::String) {
                    (#query_str, self.id.to_string())
                }
                /// Executes the many_to_many relation query against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter).
                pub fn #load_method_name(&self, db: &dyn ::yav::server::adapters::DatabaseAdapter) -> ::std::result::Result<::std::vec::Vec<::std::collections::HashMap<::std::string::String, ::std::string::String>>, ::std::string::String> {
                    let (sql, id_param) = self.#method_name();
                    db.query_rows(sql, &[id_param])
                }
            });
        }
    }

    // --- Unique columns list ---
    let unique_cols: Vec<&str> = sql_fields
        .iter()
        .filter(|f| f.config.unique)
        .map(|f| f.config.column_name.as_str())
        .collect();

    // --- DDL CREATE TABLE IF NOT EXISTS ---
    let ddl_cols: Vec<String> = sql_fields
        .iter()
        .map(|f| {
            let sql_ty = rust_type_to_sql(&f._ty);
            let mut col_def = format!("{} {}", f.config.column_name, sql_ty);
            if f.config.column_name == *pk {
                col_def.push_str(" PRIMARY KEY");
            } else if f.config.unique {
                col_def.push_str(" UNIQUE");
            }
            col_def
        })
        .collect();
    let create_table_sql_str = format!(
        "CREATE TABLE IF NOT EXISTS {table_name} ({})",
        ddl_cols.join(", ")
    );

    // --- Hydration assignments for from_row_map ---
    let hydrate_fields: Vec<TokenStream> = model_fields
        .iter()
        .map(|f| {
            let ident = &f.ident;
            if f.config.skip {
                quote! {
                    #ident: ::std::default::Default::default()
                }
            } else {
                let col_name = &f.config.column_name;
                quote! {
                    #ident: ::yav::server::db::FromDbValue::from_db_value(
                        row.get(#col_name).map(|s| s.as_str())
                    ).map_err(|e| format!("column '{}': {e}", #col_name))?
                }
            }
        })
        .collect();

    // --- Build the INSERT query string ---
    let insert_cols_str = insert_cols.join(", ");
    let insert_placeholders_str = insert_placeholders.join(", ");
    let (insert_query_str, insert_exec_query_str) = if insert_cols.is_empty() {
        (
            format!("INSERT INTO {table_name} DEFAULT VALUES RETURNING *"),
            format!("INSERT INTO {table_name} DEFAULT VALUES"),
        )
    } else {
        (
            format!("INSERT INTO {table_name} ({insert_cols_str}) VALUES ({insert_placeholders_str}) RETURNING *"),
            format!("INSERT INTO {table_name} ({insert_cols_str}) VALUES ({insert_placeholders_str})"),
        )
    };

    // --- Build the UPDATE query string ---
    let update_set_str = update_set_clauses.join(", ");
    let update_query_str =
        format!("UPDATE {table_name} SET {update_set_str} WHERE {pk} = {update_pk_placeholder}");

    let find_by_id_param_sql = format!("SELECT * FROM {table_name} WHERE {pk} = $1");
    let delete_by_id_param_sql = format!("DELETE FROM {table_name} WHERE {pk} = $1");
    let count_sql = format!("SELECT COUNT(*) AS cnt FROM {table_name}");

    // --- Build tokens ---
    let pk_ident = pk_field.cloned().unwrap_or_else(|| format_ident!("id"));

    let tokens = quote! {
        impl #struct_name {
            /// Returns the SQL table name for this model.
            pub fn table_name() -> &'static str {
                #table_name
            }

            /// Returns the primary key column name.
            pub fn primary_key() -> &'static str {
                #pk
            }

            /// Returns all mapped column names.
            pub fn columns() -> &'static [&'static str] {
                &[ #( #column_names ),* ]
            }

            /// Returns the number of mapped columns.
            pub fn column_count() -> usize {
                #column_count
            }

            /// Returns columns marked with `#[model(unique)]`.
            pub fn unique_columns() -> &'static [&'static str] {
                &[ #( #unique_cols ),* ]
            }

            /// Returns the `CREATE TABLE IF NOT EXISTS` DDL statement for this model.
            pub fn create_table_sql() -> &'static str {
                #create_table_sql_str
            }

            /// Hydrate an instance of this model from a string-keyed database row map.
            pub fn from_row_map(
                row: &::std::collections::HashMap<::std::string::String, ::std::string::String>,
            ) -> ::std::result::Result<Self, ::std::string::String> {
                Ok(Self {
                    #( #hydrate_fields ),*
                })
            }

            /// Ensure the table for this model exists by running `CREATE TABLE IF NOT EXISTS`.
            pub fn migrate_up(
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                db.execute(#create_table_sql_str, &[])
            }

            /// Execute a parameterized `SELECT` by primary key against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter).
            pub fn find_by_id<T: ::std::fmt::Display>(
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
                id: T,
            ) -> ::std::result::Result<::std::option::Option<Self>, ::std::string::String> {
                let rows = db.query_rows(#find_by_id_param_sql, &[id.to_string()])?;
                match rows.into_iter().next() {
                    Some(row) => Self::from_row_map(&row).map(Some),
                    None => Ok(None),
                }
            }

            /// Execute a `SELECT *` with optional `LIMIT` and `OFFSET` against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter).
            pub fn find_all(
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
                limit: ::std::option::Option<u32>,
                offset: ::std::option::Option<u32>,
            ) -> ::std::result::Result<::std::vec::Vec<Self>, ::std::string::String> {
                let sql = Self::find_all_query(limit, offset);
                let rows = db.query_rows(&sql, &[])?;
                rows.into_iter().map(|r| Self::from_row_map(&r)).collect()
            }

            /// Returns a paginated `SELECT * ... LIMIT ... OFFSET ...` SQL query (1-based `page`).
            pub fn paginate_query(page: u32, per_page: u32) -> ::std::string::String {
                let safe_per_page = per_page.max(1);
                let safe_page = page.max(1);
                let offset = safe_page.saturating_sub(1).saturating_mul(safe_per_page);
                Self::find_all_query(Some(safe_per_page), Some(offset))
            }

            /// Execute a paginated `SELECT *` query against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter) (1-based `page`).
            pub fn paginate(
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
                page: u32,
                per_page: u32,
            ) -> ::std::result::Result<::std::vec::Vec<Self>, ::std::string::String> {
                let sql = Self::paginate_query(page, per_page);
                let rows = db.query_rows(&sql, &[])?;
                rows.into_iter().map(|r| Self::from_row_map(&r)).collect()
            }

            /// Returns a parameterized keyset/cursor pagination SQL query (`WHERE pk > $1 ORDER BY pk ASC LIMIT $2`).
            pub fn paginate_cursor_sql() -> ::std::string::String {
                format!("SELECT * FROM {} WHERE {} > $1 ORDER BY {} ASC LIMIT $2", #table_name, #pk, #pk)
            }

            /// Returns a parameterized soft-delete SQL statement setting `deleted_at = $2`.
            pub fn soft_delete_sql() -> ::std::string::String {
                format!("UPDATE {} SET deleted_at = $2 WHERE {} = $1", #table_name, #pk)
            }

            /// Returns a query selecting only active (non-soft-deleted) rows (`WHERE deleted_at IS NULL`).
            pub fn find_active_sql() -> ::std::string::String {
                format!("SELECT * FROM {} WHERE deleted_at IS NULL", #table_name)
            }

            /// Execute `SELECT COUNT(*) AS cnt` against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter).
            pub fn count(
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                let rows = db.query_rows(#count_sql, &[])?;
                if let Some(row) = rows.first() {
                    if let Some(raw) = row.get("cnt").or_else(|| row.values().next()) {
                        return raw
                            .trim()
                            .parse::<u64>()
                            .map_err(|e| format!("Invalid COUNT(*) result '{raw}': {e}"));
                    }
                }
                Ok(0)
            }

            /// Insert this record into the database using parameterized bindings.
            pub fn insert(
                &self,
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                let values = vec![
                    #( self.#insert_field_idents.to_string() ),*
                ];
                db.execute(#insert_exec_query_str, &values)
            }

            /// Update this record in the database by primary key using parameterized bindings.
            pub fn update(
                &self,
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                let (sql, values) = self.update_query();
                db.execute(sql, &values)
            }

            /// Delete a record by primary key using parameterized bindings.
            pub fn delete_by_id<T: ::std::fmt::Display>(
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
                id: T,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                db.execute(#delete_by_id_param_sql, &[id.to_string()])
            }

            /// Delete this record from the database by its primary key.
            pub fn delete(
                &self,
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                Self::delete_by_id(db, &self.#pk_ident)
            }

            /// Broadcast a table-level invalidation to [`global_live_queries`](::yav::server::live_query::global_live_queries).
            pub fn notify_table_change() {
                ::yav::server::live_query::global_live_queries().invalidate_table(#table_name);
            }

            /// Broadcast a row-level invalidation for this record to [`global_live_queries`](::yav::server::live_query::global_live_queries).
            pub fn notify_row_change(&self) {
                ::yav::server::live_query::global_live_queries()
                    .invalidate_row(#table_name, self.#pk_ident.to_string());
            }

            /// Insert this record and notify subscribed SSE `LiveQuery` clients on success.
            pub fn insert_live(
                &self,
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                let n = self.insert(db)?;
                Self::notify_table_change();
                Ok(n)
            }

            /// Update this record and notify subscribed SSE `LiveQuery` clients on success.
            pub fn update_live(
                &self,
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                let n = self.update(db)?;
                self.notify_row_change();
                Ok(n)
            }

            /// Delete this record and notify subscribed SSE `LiveQuery` clients on success.
            pub fn delete_live(
                &self,
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<u64, ::std::string::String> {
                let n = self.delete(db)?;
                self.notify_row_change();
                Ok(n)
            }

            /// Returns a `SELECT` query to find a row by primary key (escapes SQL string literals).
            #[deprecated(note = "Use parameterized `find_by_id` instead of string-interpolated SQL")]
            pub fn find_by_id_query<T: ::std::fmt::Display>(id: T) -> ::std::string::String {
                let escaped = id.to_string().replace('\0', "").replace('\'', "''");
                format!("SELECT * FROM {} WHERE {} = '{}'", #table_name, #pk, escaped)
            }

            /// Returns a SELECT ALL query with optional LIMIT.
            pub fn find_all_query(limit: Option<u32>, offset: Option<u32>) -> ::std::string::String {
                let mut q = format!("SELECT * FROM {}", #table_name);
                if let Some(l) = limit {
                    q.push_str(&format!(" LIMIT {}", l));
                }
                if let Some(o) = offset {
                    q.push_str(&format!(" OFFSET {}", o));
                }
                q
            }

            /// Returns a COUNT query.
            pub fn count_query() -> &'static str {
                concat!("SELECT COUNT(*) FROM ", #table_name)
            }

            /// Returns the INSERT query and the bind values as strings.
            pub fn insert_query(&self) -> (&'static str, ::std::vec::Vec<::std::string::String>) {
                let values = vec![
                    #( self.#insert_field_idents.to_string() ),*
                ];
                (#insert_query_str, values)
            }

            /// Returns the UPDATE query and the bind values as strings.
            pub fn update_query(&self) -> (&'static str, ::std::vec::Vec<::std::string::String>) {
                let mut values = vec![
                    #( self.#update_field_idents.to_string() ),*
                ];
                values.push(self.#pk_ident.to_string());
                (#update_query_str, values)
            }

            /// Returns a `DELETE` query for the given primary key value (escapes SQL string literals).
            #[deprecated(note = "Use parameterized `delete_by_id` instead of string-interpolated SQL")]
            pub fn delete_query<T: ::std::fmt::Display>(id: T) -> ::std::string::String {
                let escaped = id.to_string().replace('\0', "").replace('\'', "''");
                format!("DELETE FROM {} WHERE {} = '{}'", #table_name, #pk, escaped)
            }

            /// Returns a DELETE query for this instance.
            #[allow(deprecated)]
            pub fn delete_self_query(&self) -> ::std::string::String {
                Self::delete_query(&self.#pk_ident)
            }

            /// Returns a fluent query builder starting with SELECT.
            pub fn select() -> #qb_ident {
                #qb_ident::new(#table_name)
            }

            /// Returns a WHERE query for the given column (validates identifier and escapes SQL literal).
            #[deprecated(note = "Use `Self::select().where_param(column, value)` for parameterized queries")]
            pub fn find_where(column: &str, value: &str) -> ::std::string::String {
                let safe_col = if #qb_ident::is_safe_ident(column) {
                    column
                } else {
                    #pk
                };
                let escaped = value.replace('\0', "").replace('\'', "''");
                format!("SELECT * FROM {} WHERE {} = '{}'", #table_name, safe_col, escaped)
            }

            #( #relation_methods )*
        }

        /// Fluent SQL query builder and executor for [`#struct_name`].
        #[derive(Clone, Debug)]
        pub struct #qb_ident {
            table: &'static str,
            selects: ::std::vec::Vec<::std::string::String>,
            wheres: ::std::vec::Vec<::std::string::String>,
            params: ::std::vec::Vec<::std::string::String>,
            order_by: ::std::option::Option<::std::string::String>,
            limit: ::std::option::Option<u32>,
            offset: ::std::option::Option<u32>,
            joins: ::std::vec::Vec<::std::string::String>,
            group_by: ::std::option::Option<::std::string::String>,
        }

        impl #qb_ident {
            /// Validate a bare SQL identifier (`[A-Za-z_][A-Za-z0-9_]*`) or dotted `table.col`.
            fn is_safe_ident(ident: &str) -> bool {
                !ident.is_empty()
                    && ident.split('.').all(|part| {
                        !part.is_empty()
                            && part.bytes().enumerate().all(|(i, b)| {
                                b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
                            })
                    })
            }

            /// Create a new query builder for the given table.
            pub fn new(table: &'static str) -> Self {
                Self {
                    table,
                    selects: ::std::vec::Vec::new(),
                    wheres: ::std::vec::Vec::new(),
                    params: ::std::vec::Vec::new(),
                    order_by: None,
                    limit: None,
                    offset: None,
                    joins: ::std::vec::Vec::new(),
                    group_by: None,
                }
            }

            /// Add columns to SELECT (defaults to `*` if empty). Invalid identifiers are ignored.
            pub fn columns(mut self, cols: &[&str]) -> Self {
                self.selects.extend(
                    cols.iter()
                        .filter(|c| **c == "*" || Self::is_safe_ident(c))
                        .map(|c| c.to_string()),
                );
                self
            }

            /// Add a static trusted WHERE clause (AND-joined). Rejects `;`, `--`, `/*`, `*/`, and NUL.
            pub fn filter(mut self, condition: &str) -> Self {
                if !condition.contains(';')
                    && !condition.contains("--")
                    && !condition.contains("/*")
                    && !condition.contains("*/")
                    && !condition.contains('\0')
                {
                    self.wheres.push(condition.to_string());
                }
                self
            }

            /// Add a parameterized `WHERE column = $N` clause (SQL-injection safe).
            /// Rejects invalid column identifiers via assertion to fail closed.
            pub fn where_param(mut self, column: &str, value: impl ::std::fmt::Display) -> Self {
                assert!(
                    Self::is_safe_ident(column),
                    "Invalid SQL column identifier in where_param: {column:?}"
                );
                self.params.push(value.to_string());
                let idx = self.params.len();
                self.wheres.push(format!("{column} = ${idx}"));
                self
            }

            /// Fallible variant of [`where_param`](Self::where_param) validating `column` against
            /// the model's declared columns.
            pub fn try_where_param(
                mut self,
                column: &str,
                value: impl ::std::fmt::Display,
            ) -> ::std::result::Result<Self, ::std::string::String> {
                if !#struct_name::columns().contains(&column) {
                    return Err(format!("Unknown column '{column}' on table '{}'", self.table));
                }
                self.params.push(value.to_string());
                let idx = self.params.len();
                self.wheres.push(format!("{column} = ${idx}"));
                Ok(self)
            }

            /// Add a WHERE column = 'value' clause (prefer [`where_param`](Self::where_param) for untrusted inputs).
            #[deprecated(note = "Use `where_param` for parameterized SQL queries")]
            pub fn where_eq(mut self, column: &str, value: &str) -> Self {
                assert!(
                    Self::is_safe_ident(column),
                    "Invalid SQL column identifier in where_eq: {column:?}"
                );
                let escaped = value.replace('\0', "").replace('\'', "''");
                self.wheres.push(format!("{column} = '{escaped}'"));
                self
            }

            /// Add an ORDER BY clause (validated to prevent SQL injection).
            pub fn order(mut self, clause: &str) -> Self {
                let valid = clause.split(',').all(|item| {
                    let mut parts = item.split_whitespace();
                    match (parts.next(), parts.next(), parts.next()) {
                        (Some(col), None, None) => Self::is_safe_ident(col),
                        (Some(col), Some(dir), None) => {
                            Self::is_safe_ident(col)
                                && (dir.eq_ignore_ascii_case("ASC")
                                    || dir.eq_ignore_ascii_case("DESC"))
                        }
                        _ => false,
                    }
                });
                if valid {
                    self.order_by = Some(clause.to_string());
                }
                self
            }

            /// Set LIMIT.
            pub fn take(mut self, n: u32) -> Self {
                self.limit = Some(n);
                self
            }

            /// Alias for [`take`](Self::take): set SQL `LIMIT`.
            pub fn limit(self, n: u32) -> Self {
                self.take(n)
            }

            /// Set OFFSET.
            pub fn skip(mut self, n: u32) -> Self {
                self.offset = Some(n);
                self
            }

            /// Alias for [`skip`](Self::skip): set SQL `OFFSET`.
            pub fn offset(self, n: u32) -> Self {
                self.skip(n)
            }

            /// Add a JOIN clause (rejects `;`, `--`, `/*`, `*/`, and NUL).
            pub fn join(mut self, clause: &str) -> Self {
                if !clause.contains(';')
                    && !clause.contains("--")
                    && !clause.contains("/*")
                    && !clause.contains("*/")
                    && !clause.contains('\0')
                {
                    self.joins.push(clause.to_string());
                }
                self
            }

            /// Add a GROUP BY clause (accepts comma-separated validated column identifiers).
            pub fn group(mut self, clause: &str) -> Self {
                if clause.split(',').all(|c| Self::is_safe_ident(c.trim())) {
                    self.group_by = Some(clause.to_string());
                }
                self
            }

            /// Build the final parameterized SQL query and bind values.
            pub fn build_parameterized(self) -> (::std::string::String, ::std::vec::Vec<::std::string::String>) {
                let params = self.params.clone();
                let sql = self.build();
                (sql, params)
            }

            /// Execute this query against a [`DatabaseAdapter`](::yav::server::adapters::DatabaseAdapter)
            /// and hydrate matching [`#struct_name`] instances.
            pub fn fetch_all(
                self,
                db: &dyn ::yav::server::adapters::DatabaseAdapter,
            ) -> ::std::result::Result<::std::vec::Vec<#struct_name>, ::std::string::String> {
                let (sql, params) = self.build_parameterized();
                let rows = db.query_rows(&sql, &params)?;
                rows.into_iter().map(|r| #struct_name::from_row_map(&r)).collect()
            }

            /// Build the final SQL query string.
            pub fn build(self) -> ::std::string::String {
                let cols = if self.selects.is_empty() {
                    "*".to_string()
                } else {
                    self.selects.join(", ")
                };
                let mut sql = format!("SELECT {} FROM {}", cols, self.table);
                for j in &self.joins {
                    sql.push(' ');
                    sql.push_str(j);
                }
                if !self.wheres.is_empty() {
                    sql.push_str(" WHERE ");
                    sql.push_str(&self.wheres.join(" AND "));
                }
                if let Some(ref g) = self.group_by {
                    sql.push_str(" GROUP BY ");
                    sql.push_str(g);
                }
                if let Some(ref o) = self.order_by {
                    sql.push_str(" ORDER BY ");
                    sql.push_str(o);
                }
                if let Some(l) = self.limit {
                    sql.push_str(&format!(" LIMIT {l}"));
                }
                if let Some(o) = self.offset {
                    sql.push_str(&format!(" OFFSET {o}"));
                }
                sql
            }
        }
    };

    Ok(tokens)
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_snake_case() {
        assert_eq!(super::snake_case("UserProfile"), "user_profile");
        assert_eq!(super::snake_case("ID"), "i_d");
        assert_eq!(super::snake_case("user"), "user");
    }

    #[test]
    fn test_naive_pluralize() {
        assert_eq!(super::naive_pluralize("user"), "users");
        assert_eq!(super::naive_pluralize("post"), "posts");
        assert_eq!(super::naive_pluralize("category"), "categories");
        assert_eq!(super::naive_pluralize("bus"), "buses");
    }
}
