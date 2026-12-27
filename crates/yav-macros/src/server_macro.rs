//! `#[server]` procedural attribute macro for type-safe Server Functions / Server Actions.
//!
//! Inspired by Next.js `"use server"` and Leptos `#[server]`, this macro transforms an async
//! Rust function into both a directly callable server function and a mountable HTTP POST
//! endpoint with automatic [`FromFormData`] extraction and validation.
//!
//! ## Generated items
//!
//! For a function `create_task`, the macro generates:
//! - `create_task_url() -> &'static str` — the HTTP endpoint path
//! - `create_task_handler() -> BoxedHandler` — an Axum-compatible handler
//! - `register_create_task(app) -> YavApp` — registers the POST route
//! - `create_task_fetch_js() -> &'static str` — a JavaScript `fetch()` wrapper for client-side calls
//!
//! # Example (illustrative, not compiled here)
//!
//! See the crate-level note in `lib.rs`: this crate's doctests cannot resolve
//! the `yav` facade. Compiled `#[server]` examples live in the `yav` docs.
//! ```rust,ignore
//! use yav::prelude::*;
//!
//! #[derive(FromFormData)]
//! pub struct CreateTaskForm {
//!     #[form(required = "Title cannot be empty")]
//!     pub title: String,
//! }
//!
//! #[server("/_actions/create-task")]
//! pub async fn create_task(input: CreateTaskForm) -> HtmlFragment {
//!     HtmlFragment::new(rsx! { <li>{ input.title }</li> })
//! }
//! ```

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{FnArg, ItemFn, LitStr, PatType, Result, Type};

fn last_type_ident(ty: &Type) -> String {
    if let Type::Path(tp) = ty {
        if let Some(seg) = tp.path.segments.last() {
            return seg.ident.to_string();
        }
    }
    String::new()
}

pub fn server_macro_impl(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let func: ItemFn = syn::parse2(item)?;
    let fn_ident = &func.sig.ident;
    let vis = &func.vis;

    let mut endpoint_override: Option<String> = None;
    let mut is_json_mode = false;
    let mut required_auth_role: Option<String> = None;
    let mut rate_limit_per_min: Option<u32> = None;
    let mut cache_tag_meta: Option<String> = None;

    if !attr.is_empty() {
        if let Ok(lit) = syn::parse2::<LitStr>(attr.clone()) {
            let val = lit.value();
            endpoint_override = Some(if val.starts_with('/') {
                val
            } else {
                format!("/{val}")
            });
        } else {
            syn::parse::Parser::parse2(
                |input: syn::parse::ParseStream| -> Result<()> {
                    while !input.is_empty() {
                        if input.peek(LitStr) {
                            let lit: LitStr = input.parse()?;
                            let val = lit.value();
                            endpoint_override = Some(if val.starts_with('/') {
                                val
                            } else {
                                format!("/{val}")
                            });
                        } else {
                            let key: syn::Ident = input.parse()?;
                            match key.to_string().as_str() {
                                "json" => {
                                    is_json_mode = true;
                                }
                                "path" => {
                                    let _ = input.parse::<syn::Token![=]>()?;
                                    let lit: LitStr = input.parse()?;
                                    let val = lit.value();
                                    endpoint_override = Some(if val.starts_with('/') {
                                        val
                                    } else {
                                        format!("/{val}")
                                    });
                                }
                                "auth" => {
                                    let _ = input.parse::<syn::Token![=]>()?;
                                    let lit: LitStr = input.parse()?;
                                    required_auth_role = Some(lit.value());
                                }
                                "rate_limit" => {
                                    let _ = input.parse::<syn::Token![=]>()?;
                                    let lit: syn::LitInt = input.parse()?;
                                    rate_limit_per_min = Some(lit.base10_parse()?);
                                }
                                "cache_tag" => {
                                    let _ = input.parse::<syn::Token![=]>()?;
                                    let lit: LitStr = input.parse()?;
                                    cache_tag_meta = Some(lit.value());
                                }
                                other => {
                                    return Err(syn::Error::new(
                                        key.span(),
                                        format!(
                                            "unknown #[server] option `{other}` (expected path string, `path = \"...\"`, `json`, `auth = \"role\"`, `rate_limit = N`, or `cache_tag = \"...\"`)"
                                        ),
                                    ));
                                }
                            }
                        }
                        if input.peek(syn::Token![,]) {
                            let _ = input.parse::<syn::Token![,]>()?;
                        }
                    }
                    Ok(())
                },
                attr,
            )?;
        }
    }

    let endpoint_path = endpoint_override.unwrap_or_else(|| format!("/_server/{fn_ident}"));

    let url_fn_ident = format_ident!("{}_url", fn_ident);
    let handler_fn_ident = format_ident!("{}_handler", fn_ident);
    let register_fn_ident = format_ident!("register_{}", fn_ident);
    let fetch_fn_ident = format_ident!("{}_fetch_js", fn_ident);
    let openapi_fn_ident = format_ident!("{}_openapi_spec", fn_ident);
    let ts_fn_ident = format_ident!("{}_ts_signature", fn_ident);
    let rate_limit_val = rate_limit_per_min.unwrap_or(0);
    let cache_tag_val = cache_tag_meta.unwrap_or_default();
    let openapi_json = format!(
        r#"{{"path":"{endpoint_path}","method":"POST","operationId":"{fn_ident}","json":{is_json_mode},"rateLimitPerMin":{rate_limit_val},"cacheTag":"{cache_tag_val}"}}"#
    );
    let ts_sig = if is_json_mode {
        format!("export declare function {fn_ident}(payload: unknown): Promise<unknown>;")
    } else {
        format!("export declare function {fn_ident}(form: FormData | HTMLFormElement): Promise<string>;")
    };

    let typed_inputs: Vec<&PatType> = func
        .sig
        .inputs
        .iter()
        .filter_map(|arg| match arg {
            FnArg::Typed(pt) => Some(pt),
            FnArg::Receiver(_) => None,
        })
        .collect();

    // Generate the client-side fetch JS stub
    let fn_name_str = fn_ident.to_string();
    let fetch_js = generate_fetch_js(&fn_name_str, &endpoint_path, &typed_inputs);

    let auth_guard = match required_auth_role {
        Some(role) => quote! {
            let __authed = __req
                .extensions()
                .get::<::yav::server::AuthUser>()
                .cloned();
            match __authed {
                ::std::option::Option::Some(ref __u) if #role.is_empty() || __u.has_role(#role) => {}
                ::std::option::Option::Some(_) => {
                    return ::yav::server::IntoResponse::into_response(
                        (::yav::server::StatusCode::FORBIDDEN, "Forbidden: missing required role"),
                    );
                }
                ::std::option::Option::None => {
                    return ::yav::server::IntoResponse::into_response(
                        (::yav::server::StatusCode::UNAUTHORIZED, "Unauthorized"),
                    );
                }
            }
        },
        None => quote! {},
    };

    let handler_body = if is_json_mode {
        match typed_inputs.len() {
            0 => quote! {
                ::yav::server::BoxedHandler::new(|__req: ::axum::extract::Request| async move {
                    #auth_guard
                    let __res = #fn_ident().await;
                    match ::serde_json::to_vec(&__res) {
                        ::std::result::Result::Ok(__body) => ::yav::server::IntoResponse::into_response((
                            ::yav::server::StatusCode::OK,
                            [(::axum::http::header::CONTENT_TYPE, "application/json")],
                            __body,
                        )),
                        ::std::result::Result::Err(__e) => ::yav::server::IntoResponse::into_response((
                            ::yav::server::StatusCode::INTERNAL_SERVER_ERROR,
                            __e.to_string(),
                        )),
                    }
                })
            },
            1 => {
                let param_ty = &typed_inputs[0].ty;
                quote! {
                    ::yav::server::BoxedHandler::new(|__req: ::axum::extract::Request| async move {
                        #auth_guard
                        let __bytes = match ::axum::body::to_bytes(__req.into_body(), 4 * 1024 * 1024).await {
                            ::std::result::Result::Ok(__b) => __b,
                            ::std::result::Result::Err(_) => {
                                return ::yav::server::IntoResponse::into_response((
                                    ::yav::server::StatusCode::BAD_REQUEST,
                                    "Request body too large or unreadable",
                                ));
                            }
                        };
                        let __parsed: #param_ty = match ::serde_json::from_slice(&__bytes) {
                            ::std::result::Result::Ok(__v) => __v,
                            ::std::result::Result::Err(__e) => {
                                return ::yav::server::IntoResponse::into_response((
                                    ::yav::server::StatusCode::UNPROCESSABLE_ENTITY,
                                    format!("Invalid JSON payload: {__e}"),
                                ));
                            }
                        };
                        let __res = #fn_ident(__parsed).await;
                        match ::serde_json::to_vec(&__res) {
                            ::std::result::Result::Ok(__body) => ::yav::server::IntoResponse::into_response((
                                ::yav::server::StatusCode::OK,
                                [(::axum::http::header::CONTENT_TYPE, "application/json")],
                                __body,
                            )),
                            ::std::result::Result::Err(__e) => ::yav::server::IntoResponse::into_response((
                                ::yav::server::StatusCode::INTERNAL_SERVER_ERROR,
                                __e.to_string(),
                            )),
                        }
                    })
                }
            }
            _ => {
                let field_idents: Vec<_> = typed_inputs
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format_ident!("__arg_{i}"))
                    .collect();
                let field_types: Vec<_> = typed_inputs.iter().map(|pt| &pt.ty).collect();
                quote! {
                    ::yav::server::BoxedHandler::new(|__req: ::axum::extract::Request| async move {
                        #auth_guard
                        let __bytes = match ::axum::body::to_bytes(__req.into_body(), 4 * 1024 * 1024).await {
                            ::std::result::Result::Ok(__b) => __b,
                            ::std::result::Result::Err(_) => {
                                return ::yav::server::IntoResponse::into_response((
                                    ::yav::server::StatusCode::BAD_REQUEST,
                                    "Request body too large or unreadable",
                                ));
                            }
                        };
                        let (#(#field_idents,)*): (#(#field_types,)*) = match ::serde_json::from_slice(&__bytes) {
                            ::std::result::Result::Ok(__v) => __v,
                            ::std::result::Result::Err(__e) => {
                                return ::yav::server::IntoResponse::into_response((
                                    ::yav::server::StatusCode::UNPROCESSABLE_ENTITY,
                                    format!("Invalid JSON tuple payload: {__e}"),
                                ));
                            }
                        };
                        let __res = #fn_ident(#(#field_idents),*).await;
                        match ::serde_json::to_vec(&__res) {
                            ::std::result::Result::Ok(__body) => ::yav::server::IntoResponse::into_response((
                                ::yav::server::StatusCode::OK,
                                [(::axum::http::header::CONTENT_TYPE, "application/json")],
                                __body,
                            )),
                            ::std::result::Result::Err(__e) => ::yav::server::IntoResponse::into_response((
                                ::yav::server::StatusCode::INTERNAL_SERVER_ERROR,
                                __e.to_string(),
                            )),
                        }
                    })
                }
            }
        }
    } else {
        match typed_inputs.len() {
            0 => {
                quote! {
                    ::yav::server::BoxedHandler::from_zero_arg(#fn_ident)
                }
            }
            1 => {
                let param_ty = &typed_inputs[0].ty;
                let ty_name = last_type_ident(param_ty);
                if ty_name == "Request" {
                    quote! {
                        ::yav::server::BoxedHandler::new(#fn_ident)
                    }
                } else if ty_name == "RouteContext" {
                    quote! {
                        ::yav::server::BoxedHandler::from_ctx(#fn_ident)
                    }
                } else if ty_name == "FormData" {
                    quote! {
                        ::yav::server::BoxedHandler::from_extractor1(#fn_ident)
                    }
                } else {
                    quote! {
                        ::yav::server::BoxedHandler::from_extractor1(|__form: ::yav::server::FormData| async move {
                            match <#param_ty as ::yav::server::FromFormData>::from_form(&__form) {
                                ::std::result::Result::Ok(__parsed) => {
                                    ::yav::server::IntoResponse::into_response(#fn_ident(__parsed).await)
                                }
                                ::std::result::Result::Err(__errs) => {
                                    ::yav::server::IntoResponse::into_response(
                                        ::yav::server::ActionResponse::errors(__errs),
                                    )
                                }
                            }
                        })
                    }
                }
            }
            _ => {
                return Err(syn::Error::new_spanned(
                    &func.sig.inputs,
                    "#[server] functions support 0 or 1 FormData argument; add `json` (`#[server(path = \"/...\", json)]`) for multi-argument serde JSON RPC",
                ));
            }
        }
    };

    Ok(quote! {
        #func

        /// Returns the HTTP endpoint URL path for the [`#fn_ident`] server function.
        #vis const fn #url_fn_ident() -> &'static str {
            #endpoint_path
        }

        /// Returns a boxed Axum/Yav handler for mounting the [`#fn_ident`] server function.
        #vis fn #handler_fn_ident() -> ::yav::server::BoxedHandler {
            #handler_body
        }

        /// Registers the [`#fn_ident`] server function as a `POST` route on a [`YavApp`](::yav::server::YavApp).
        #vis fn #register_fn_ident(app: ::yav::server::YavApp) -> ::yav::server::YavApp {
            app.post(#endpoint_path, #handler_fn_ident())
        }

        /// Returns a JavaScript `fetch()` wrapper string for calling this server function from the client.
        ///
        /// The generated function submits a `FormData` or JSON payload via `POST` and
        /// returns a `Promise` resolving to the response text (HTML fragment, JSON, etc.).
        #vis const fn #fetch_fn_ident() -> &'static str {
            #fetch_js
        }

        /// Returns OpenAPI 3.1 endpoint metadata JSON emitted by `#[server]`.
        #vis const fn #openapi_fn_ident() -> &'static str {
            #openapi_json
        }

        /// Returns a TypeScript client declaration signature emitted by `#[server]`.
        #vis const fn #ts_fn_ident() -> &'static str {
            #ts_sig
        }
    })
}

/// Generate a JavaScript fetch wrapper for client-side server action calls.
fn generate_fetch_js(fn_name: &str, endpoint: &str, inputs: &[&PatType]) -> String {
    let has_input = !inputs.is_empty();
    let esc_endpoint = endpoint.replace('\\', "\\\\").replace('\'', "\\'");

    if has_input {
        format!(
            r#"async function {fn_name}(formDataOrObj) {{
  var body;
  var headers = {{}};
  var csrfToken = document.querySelector('meta[name="csrf-token"]');
  if (csrfToken && csrfToken.content) {{
    try {{
      var u = new URL('{esc_endpoint}', window.location.href);
      if (u.origin === window.location.origin) headers['x-csrf-token'] = csrfToken.content;
    }} catch (_) {{}}
  }}
  if (formDataOrObj instanceof FormData) {{
    body = formDataOrObj;
  }} else if (formDataOrObj instanceof HTMLFormElement) {{
    body = new FormData(formDataOrObj);
  }} else {{
    body = JSON.stringify(formDataOrObj);
    headers['Content-Type'] = 'application/json';
  }}
  var res = await fetch('{esc_endpoint}', {{ method: 'POST', headers: headers, body: body }});
  if (!res.ok) throw new Error('Server action failed: ' + res.status);
  var ct = res.headers.get('content-type') || '';
  if (ct.includes('application/json')) return res.json();
  return res.text();
}}"#
        )
    } else {
        format!(
            r#"async function {fn_name}() {{
  var headers = {{}};
  var csrfToken = document.querySelector('meta[name="csrf-token"]');
  if (csrfToken && csrfToken.content) {{
    try {{
      var u = new URL('{esc_endpoint}', window.location.href);
      if (u.origin === window.location.origin) headers['x-csrf-token'] = csrfToken.content;
    }} catch (_) {{}}
  }}
  var res = await fetch('{esc_endpoint}', {{ method: 'POST', headers: headers }});
  if (!res.ok) throw new Error('Server action failed: ' + res.status);
  var ct = res.headers.get('content-type') || '';
  if (ct.includes('application/json')) return res.json();
  return res.text();
}}"#
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn test_server_macro_json_auth_rate_limit_and_cache_tag() {
        let attr = quote!(
            path = "/_rpc/sum",
            json,
            auth = "admin",
            rate_limit = 30,
            cache_tag = "sums"
        );
        let item = quote!(
            pub async fn sum_nums(a: i32, b: i32) -> i32 {
                a + b
            }
        );
        let out = server_macro_impl(attr, item)
            .expect("macro should expand")
            .to_string();
        assert!(out.contains("sum_nums_openapi_spec"));
        assert!(out.contains("sum_nums_ts_signature"));
        assert!(out.contains(r#""rateLimitPerMin":30"#) || out.contains("rateLimitPerMin\\\":30"));
        assert!(out.contains("admin"));
        assert!(out.contains("sums"));
    }

    #[test]
    fn test_server_macro_rejects_multi_arg_without_json() {
        let attr = quote!("/_actions/bad");
        let item = quote!(
            pub async fn bad(a: i32, b: i32) -> i32 {
                a + b
            }
        );
        assert!(server_macro_impl(attr, item).is_err());
    }
}
