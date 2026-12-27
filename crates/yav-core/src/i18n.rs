//! Lightweight internationalization (i18n) engine.
//!
//! Provides locale resolution, translation dictionary storage, and variable interpolation
//! with zero external dependencies.

use std::collections::HashMap;

/// CLDR cardinal plural category for integer counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    /// Suffix string used to form `{key_prefix}_{suffix}` catalog keys.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

/// Resolve the CLDR cardinal plural category for `locale` and integer `count`.
///
/// Covers `en`, `de`, `es`, `it`, `pt`, `nl` (one/other), `fr` (0 and 1 -> one),
/// `ja`/`zh`/`ko` (always other), `pl` (one/few/many/other), `ru`/`uk` (one/few/many/other),
/// and `ar` (zero/one/two/few/many/other).
#[must_use]
pub fn cldr_plural_category(locale: &str, count: u64) -> PluralCategory {
    let base = locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase();
    let mod10 = count % 10;
    let mod100 = count % 100;
    match base.as_str() {
        "fr" => {
            if count <= 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
        "ja" | "zh" | "ko" => PluralCategory::Other,
        "pl" => {
            if count == 1 {
                PluralCategory::One
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                PluralCategory::Few
            } else {
                PluralCategory::Many
            }
        }
        "ru" | "uk" => {
            if mod10 == 1 && mod100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                PluralCategory::Few
            } else {
                PluralCategory::Many
            }
        }
        "ar" => match count {
            0 => PluralCategory::Zero,
            1 => PluralCategory::One,
            2 => PluralCategory::Two,
            _ if (3..=10).contains(&mod100) => PluralCategory::Few,
            _ if (11..=99).contains(&mod100) => PluralCategory::Many,
            _ => PluralCategory::Other,
        },
        _ => {
            if count == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

fn locale_separators(locale: &str) -> (char, char) {
    let base = locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase();
    match base.as_str() {
        "fr" | "ru" | "uk" | "pl" => ('\u{00A0}', ','),
        "de" | "es" | "it" | "pt" | "nl" => ('.', ','),
        _ => (',', '.'),
    }
}

/// Format a floating-point number with locale-appropriate grouping and decimal separators.
///
/// Supports Swiss apostrophe grouping (`de-CH`, `fr-CH`, `it-CH`) and Indian
/// lakh/crore 2-2-3 grouping (`en-IN`, `hi`).
#[must_use]
pub fn format_number(locale: &str, value: f64, decimals: usize) -> String {
    let norm = locale.to_ascii_lowercase().replace('_', "-");
    let base = norm.split('-').next().unwrap_or(norm.as_str());
    let (thousands_sep, decimal_sep) = if norm.ends_with("-ch") {
        ('\'', '.')
    } else {
        locale_separators(locale)
    };
    let is_indian = norm == "en-in" || base == "hi";
    let sign = if value.is_sign_negative() && value != 0.0 {
        "-"
    } else {
        ""
    };
    let abs_str = format!("{:.prec$}", value.abs(), prec = decimals.min(8));
    let (int_part, frac_part) = match abs_str.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (abs_str.as_str(), None),
    };
    let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 2);
    let len = int_part.len();
    for (idx, ch) in int_part.chars().enumerate() {
        let remaining = len - idx;
        let insert_sep = if idx == 0 {
            false
        } else if is_indian && len > 3 {
            remaining == 3 || (remaining > 3 && (remaining - 3).is_multiple_of(2))
        } else {
            remaining.is_multiple_of(3)
        };
        if insert_sep {
            grouped.push(thousands_sep);
        }
        grouped.push(ch);
    }
    match frac_part {
        Some(f) if !f.is_empty() => format!("{sign}{grouped}{decimal_sep}{f}"),
        _ => format!("{sign}{grouped}"),
    }
}

/// Resolve the English/French/Spanish ordinal suffix category for `count`.
#[must_use]
pub fn format_ordinal(locale: &str, count: u64) -> String {
    let base = locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase();
    match base.as_str() {
        "fr" => {
            if count == 1 {
                "1er".to_string()
            } else {
                format!("{count}e")
            }
        }
        "es" | "it" | "pt" => format!("{count}.º"),
        _ => {
            let mod100 = count % 100;
            let suffix = if (11..=13).contains(&mod100) {
                "th"
            } else {
                match count % 10 {
                    1 => "st",
                    2 => "nd",
                    3 => "rd",
                    _ => "th",
                }
            };
            format!("{count}{suffix}")
        }
    }
}

/// Format a currency amount according to `locale` conventions and ISO 4217 `currency` code.
///
/// Honors 0-decimal currencies (`JPY`, `KRW`, `VND`), 2-decimal currencies, and
/// 3-decimal ISO 4217 currencies (`BHD`, `KWD`, `OMR`, `TND`, `JOD`).
#[must_use]
pub fn format_currency(locale: &str, amount: f64, currency: &str) -> String {
    let code = currency.to_ascii_uppercase();
    let decimals = match code.as_str() {
        "JPY" | "KRW" | "VND" => 0,
        "BHD" | "KWD" | "OMR" | "TND" | "JOD" => 3,
        _ => 2,
    };
    let formatted = format_number(locale, amount, decimals);
    let symbol = match code.as_str() {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "CHF" => "CHF",
        _ => code.as_str(),
    };
    let base = locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase();
    if matches!(base.as_str(), "fr" | "de" | "es" | "pl" | "ru" | "uk") {
        format!("{formatted}\u{00A0}{symbol}")
    } else if symbol.len() == 1 || matches!(symbol, "CHF") {
        format!("{symbol}{formatted}")
    } else {
        format!("{formatted} {symbol}")
    }
}

/// Format an ISO calendar date (`"YYYY-MM-DD"`) into a locale-aware display string.
/// Returns the input unchanged if it is not formatted as `YYYY-MM-DD`.
#[must_use]
pub fn format_date_iso(locale: &str, iso_date: &str) -> String {
    let parts: Vec<&str> = iso_date.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return iso_date.to_string();
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        parts[0].parse::<u32>(),
        parts[1].parse::<usize>(),
        parts[2].parse::<u32>(),
    ) else {
        return iso_date.to_string();
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return iso_date.to_string();
    }
    let base = locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase();
    match base.as_str() {
        "fr" | "es" | "it" | "pt" => format!("{day:02}/{month:02}/{year:04}"),
        "de" | "pl" | "ru" | "uk" => format!("{day:02}.{month:02}.{year:04}"),
        "ja" | "zh" => format!("{year:04}/{month:02}/{day:02}"),
        _ => {
            const EN_MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            format!("{} {day}, {year:04}", EN_MONTHS[month - 1])
        }
    }
}

impl I18n {
    /// Translate using CLDR plural category selection (`zero`, `one`, `two`, `few`, `many`, `other`)
    /// with automatic fallback to `{key_prefix}_other` and `{count}` interpolation.
    pub fn plural_cldr(
        &self,
        locale: &str,
        count: u64,
        key_prefix: &str,
        params: &[(&str, &str)],
    ) -> String {
        let cat = cldr_plural_category(locale, count);
        let exact_key = format!("{key_prefix}_{}", cat.as_str());
        let target_key = if self.has_key(locale, &exact_key) {
            exact_key
        } else {
            format!("{key_prefix}_other")
        };
        let mut all_params = params.to_vec();
        let count_str = count.to_string();
        all_params.push(("count", &count_str));
        self.translate(locale, &target_key, &all_params)
    }
}

/// An internationalization catalog and translator.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct I18n {
    default_locale: String,
    supported_locales: Vec<String>,
    dictionary: HashMap<String, HashMap<String, String>>,
}

impl I18n {
    /// Create a new i18n instance with a default fallback locale (e.g. `"en"` or `"fr"`).
    pub fn new(default_locale: impl Into<String>) -> Self {
        let def = default_locale.into();
        Self {
            supported_locales: vec![def.clone()],
            default_locale: def,
            dictionary: HashMap::new(),
        }
    }

    /// Return the default fallback locale code (e.g. `"en"`).
    pub fn default_locale(&self) -> &str {
        &self.default_locale
    }

    /// Declare supported locales (e.g. `["en", "fr", "es"]`).
    pub fn supported_locales(
        mut self,
        locales: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.supported_locales = locales.into_iter().map(Into::into).collect();
        if !self.supported_locales.contains(&self.default_locale) {
            self.supported_locales.push(self.default_locale.clone());
        }
        self
    }

    /// Add a single translation key/value for a locale.
    pub fn add_translation(
        mut self,
        locale: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        let loc = locale.into();
        self.dictionary
            .entry(loc)
            .or_default()
            .insert(key.into(), value.into());
        self
    }

    /// Add multiple translation pairs for a locale.
    pub fn add_translations(
        mut self,
        locale: impl Into<String>,
        entries: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        let loc = locale.into();
        let map = self.dictionary.entry(loc).or_default();
        for (k, v) in entries {
            map.insert(k.into(), v.into());
        }
        self
    }

    /// Look up a translation key, falling back to the default locale, then the key itself.
    pub fn t(&self, locale: &str, key: &str) -> String {
        self.translate(locale, key, &[])
    }

    /// Look up a translation key and interpolate parameters formatted as `{param_name}`
    /// in a single pass.
    ///
    /// Returns a plain `String` suitable for rendering inside `rsx!` (where [`crate::Node::Text`]
    /// automatically HTML-escapes text nodes). If you are injecting the translated string directly
    /// into raw HTML outside `rsx!`, use [`Self::translate_escaped`].
    pub fn translate(&self, locale: &str, key: &str, params: &[(&str, &str)]) -> String {
        let raw = self.lookup_raw(locale, key);
        interpolate_single_pass(raw, params, false)
    }

    /// Look up a translation key and interpolate parameters with HTML-escaping applied to
    /// each parameter value in a single pass.
    pub fn translate_escaped(&self, locale: &str, key: &str, params: &[(&str, &str)]) -> String {
        let raw = self.lookup_raw(locale, key);
        interpolate_single_pass(raw, params, true)
    }

    /// Alias for [`Self::translate`] (un-escaped parameter interpolation).
    pub fn translate_raw(&self, locale: &str, key: &str, params: &[(&str, &str)]) -> String {
        self.translate(locale, key, params)
    }

    fn lookup_raw<'a>(&'a self, locale: &str, key: &'a str) -> &'a str {
        self.dictionary
            .get(locale)
            .and_then(|m| m.get(key))
            .or_else(|| {
                self.dictionary
                    .get(&self.default_locale)
                    .and_then(|m| m.get(key))
            })
            .map(|s| s.as_str())
            .unwrap_or(key)
    }

    /// Check if a key is present in the dictionary for a locale (or default fallback).
    pub fn has_key(&self, locale: &str, key: &str) -> bool {
        self.dictionary
            .get(locale)
            .map(|m| m.contains_key(key))
            .unwrap_or(false)
            || self
                .dictionary
                .get(&self.default_locale)
                .map(|m| m.contains_key(key))
                .unwrap_or(false)
    }

    /// Translate with pluralization rules based on a numeric `count`.
    ///
    /// Evaluates `{key_prefix}_zero` (when count is 0), `{key_prefix}_one` (when count is 1),
    /// or `{key_prefix}_other`. Automatically injects `{count}` as an interpolation parameter.
    pub fn plural(
        &self,
        locale: &str,
        count: usize,
        key_prefix: &str,
        params: &[(&str, &str)],
    ) -> String {
        let zero_key = format!("{key_prefix}_zero");
        let suffix = match count {
            0 if self.has_key(locale, &zero_key) => "_zero",
            1 => "_one",
            _ => "_other",
        };
        let target_key = format!("{key_prefix}{suffix}");
        let mut all_params = params.to_vec();
        let count_str = count.to_string();
        all_params.push(("count", &count_str));
        self.translate(locale, &target_key, &all_params)
    }

    /// Load translation entries from a structured string (key = value or key: value, one per line).
    ///
    /// Ignores blank lines and comments starting with `#`.
    pub fn load_catalog_str(mut self, locale: impl Into<String>, catalog_content: &str) -> Self {
        let loc = locale.into();
        if !self.supported_locales.contains(&loc) {
            self.supported_locales.push(loc.clone());
        }
        let map = self.dictionary.entry(loc).or_default();

        for line in catalog_content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }

            // Prefer `=` over `:` so values/keys containing `:` (e.g. URLs or `error:title = ...`)
            // are parsed accurately; fall back to `:` only when `=` is absent.
            let split_pos = trimmed.find('=').or_else(|| trimmed.find(':'));
            if let Some(pos) = split_pos {
                let k = &trimmed[..pos];
                let v = &trimmed[pos + 1..];
                let key = unquote_single_pair(k.trim());
                let val = unquote_single_pair(v.trim());
                map.insert(key.to_string(), val.to_string());
            }
        }
        self
    }

    /// Resolve the most appropriate locale given an optional user preference or `Accept-Language` header.
    ///
    /// Respects RFC 9110 `;q=` quality weights (sorting higher weights first and ignoring `;q=0`).
    pub fn resolve_locale(&self, accept_language: Option<&str>, preferred: Option<&str>) -> String {
        // 1. Direct explicit preference
        if let Some(pref) = preferred {
            let trimmed = pref.trim();
            if let Some(matched) = self.match_supported(trimmed) {
                return matched;
            }
            let lang = trimmed.split(['-', '_']).next().unwrap_or(trimmed);
            if let Some(matched) = self.match_supported(lang) {
                return matched;
            }
        }

        // 2. HTTP Accept-Language parsing with RFC 9110 quality weights (;q=0.8)
        if let Some(header_val) = accept_language {
            let mut candidates: Vec<(&str, f32)> = Vec::new();
            for entry in header_val.split(',') {
                let mut parts = entry.split(';');
                let tag = parts.next().unwrap_or("").trim();
                if tag.is_empty() {
                    continue;
                }
                let mut q: f32 = 1.0;
                for param in parts {
                    let param = param.trim();
                    if let Some(val_str) = param
                        .strip_prefix("q=")
                        .or_else(|| param.strip_prefix("Q="))
                    {
                        if let Ok(parsed) = val_str.trim().parse::<f32>() {
                            q = parsed.clamp(0.0, 1.0);
                        }
                    }
                }
                // RFC 9110: q=0 means "not acceptable"
                if q > 0.0 {
                    candidates.push((tag, q));
                }
            }

            // Stable sort by quality descending
            candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

            for (tag, _) in candidates {
                if tag == "*" {
                    return self.default_locale.clone();
                }
                if let Some(matched) = self.match_supported(tag) {
                    return matched;
                }
                let base = tag.split(['-', '_']).next().unwrap_or(tag);
                if let Some(matched) = self.match_supported(base) {
                    return matched;
                }
            }
        }

        self.default_locale.clone()
    }

    fn match_supported(&self, loc: &str) -> Option<String> {
        self.supported_locales
            .iter()
            .find(|s| s.eq_ignore_ascii_case(loc))
            .cloned()
    }

    /// Serialize the internal translation dictionary to a JSON string without external dependencies.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let mut loc_iter = self.dictionary.iter().peekable();
        while let Some((loc, entries)) = loc_iter.next() {
            out.push('"');
            out.push_str(&escape_json(loc));
            out.push_str("\":{");
            let mut ent_iter = entries.iter().peekable();
            while let Some((k, v)) = ent_iter.next() {
                out.push('"');
                out.push_str(&escape_json(k));
                out.push_str("\":\"");
                out.push_str(&escape_json(v));
                out.push('"');
                if ent_iter.peek().is_some() {
                    out.push(',');
                }
            }
            out.push('}');
            if loc_iter.peek().is_some() {
                out.push(',');
            }
        }
        out.push('}');
        out
    }

    /// Generate an embedded client-side script that enables dynamic language switching in the browser.
    ///
    /// Automatically translates:
    /// - Elements with `data-i18n="key"` (updates `textContent`)
    /// - Elements with `data-i18n-attr="attr:key, attr2:key2"` (updates attributes like `placeholder`, `title`, `aria-label`)
    ///
    /// Exposes `window.yavI18n.setLocale(loc)` and synchronizes `document.documentElement.lang` and the `yav_locale` cookie.
    pub fn client_script(&self, current_locale: &str) -> String {
        let json = self.to_json();
        let safe_locale = escape_json(current_locale);
        format!(
            r##"<script id="yav-i18n-payload" type="application/json">{json}</script>
<script>(function(){{var SAFE_ATTRS={{placeholder:1,title:1,'aria-label':1,'aria-description':1,alt:1,label:1}};var p=document.getElementById('yav-i18n-payload');var d=p?JSON.parse(p.textContent||'{{}}'):{{}};window.yavI18n={{locale:"{safe_locale}",setLocale:function(loc){{if(!Object.prototype.hasOwnProperty.call(d,loc))return;this.locale=loc;document.documentElement.lang=loc;var sec=window.location.protocol==='https:'?';Secure':'';document.cookie='yav_locale='+encodeURIComponent(loc)+';path=/;max-age=31536000;SameSite=Lax'+sec;var dict=d[loc];document.querySelectorAll('[data-i18n]').forEach(function(el){{var k=el.getAttribute('data-i18n');if(Object.prototype.hasOwnProperty.call(dict,k))el.textContent=dict[k]}});document.querySelectorAll('[data-i18n-placeholder]').forEach(function(el){{var k=el.getAttribute('data-i18n-placeholder');if(Object.prototype.hasOwnProperty.call(dict,k))el.setAttribute('placeholder',dict[k])}});document.querySelectorAll('[data-i18n-attr]').forEach(function(el){{var s=el.getAttribute('data-i18n-attr');s.split(',').forEach(function(pair){{var idx=pair.indexOf(':');if(idx>0){{var attr=pair.slice(0,idx).trim().toLowerCase();var key=pair.slice(idx+1).trim();if(SAFE_ATTRS[attr]&&Object.prototype.hasOwnProperty.call(dict,key))el.setAttribute(attr,dict[key])}} }})}})}};}})();</script>"##,
            json = json,
            safe_locale = safe_locale,
        )
    }

    /// Return [`Self::client_script`] as a [`crate::Node::Raw`].
    pub fn client_script_node(&self, current_locale: &str) -> crate::Node {
        crate::Node::raw(self.client_script(current_locale))
    }
}

fn unquote_single_pair(s: &str) -> &str {
    if s.len() >= 2 {
        if let (Some(first), Some(last)) = (s.chars().next(), s.chars().last()) {
            if (first == '"' && last == '"') || (first == '\'' && last == '\'') {
                return &s[1..s.len() - 1];
            }
        }
    }
    s
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Interpolates `{placeholder}` tokens in `template` in a single pass so parameter values
/// containing `{other}` are never re-expanded by subsequent parameters.
fn interpolate_single_pass(template: &str, params: &[(&str, &str)], escape_values: bool) -> String {
    if params.is_empty() || !template.contains('{') {
        return template.to_string();
    }

    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;

    while let Some(open_idx) = rest.find('{') {
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 1..];

        if let Some(close_idx) = after_open.find('}') {
            let candidate_key = &after_open[..close_idx];
            if !candidate_key.contains('{') {
                if let Some(&(_, val)) = params.iter().find(|&&(k, _)| k == candidate_key) {
                    if escape_values {
                        out.push_str(&crate::escape::escape_html(val));
                    } else {
                        out.push_str(val);
                    }
                    rest = &after_open[close_idx + 1..];
                    continue;
                }
            }
        }

        out.push('{');
        rest = after_open;
    }

    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
//  i18n Routing — locale-prefixed URL generation
// ---------------------------------------------------------------------------

/// Generates a locale-prefixed URL path.
///
/// # Examples
/// ```rust,ignore
/// assert_eq!(i18n_path("fr", "/about"), "/fr/about");
/// assert_eq!(i18n_path("en", "/"), "/en/");
/// ```
pub fn i18n_path(locale: &str, path: &str) -> String {
    let clean_loc = locale.trim_matches('/');
    if path.is_empty() || path == "/" {
        return format!("/{clean_loc}/");
    }
    if path.starts_with('/') {
        format!("/{clean_loc}{path}")
    } else {
        format!("/{clean_loc}/{path}")
    }
}

/// Extract the locale prefix from a request path.
///
/// Returns `(locale, remaining_path)` if the first segment matches a known locale.
pub fn extract_locale_from_path<'a>(
    path: &'a str,
    supported: &[String],
) -> (Option<&'a str>, &'a str) {
    let trimmed = path.trim_start_matches('/');
    if let Some(slash_pos) = trimmed.find('/') {
        let candidate = &trimmed[..slash_pos];
        if supported.iter().any(|s| s.eq_ignore_ascii_case(candidate)) {
            return (Some(candidate), &trimmed[slash_pos..]);
        }
    } else if supported.iter().any(|s| s.eq_ignore_ascii_case(trimmed)) {
        return (Some(trimmed), "/");
    }
    (None, path)
}

/// RTL (right-to-left) locale detection.
///
/// Returns `true` if the given locale code is for a right-to-left language.
pub fn is_rtl_locale(locale: &str) -> bool {
    let lang = locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_lowercase();
    matches!(
        lang.as_str(),
        "ar" | "he" | "fa" | "ur" | "ps" | "sd" | "yi" | "ku" | "ckb" | "dv" | "syr"
    )
}

/// Returns the `dir` attribute value for a locale (`"rtl"` or `"ltr"`).
pub fn locale_dir(locale: &str) -> &'static str {
    if is_rtl_locale(locale) {
        "rtl"
    } else {
        "ltr"
    }
}

/// Extract all translation keys used in source code.
///
/// Scans for `t!("key")` and `t_strict!("key")` patterns. This is a simple
/// regex-free scanner — it finds string literals inside `t!()` calls.
pub fn extract_keys_from_source(source: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for pattern in &["t!(\"", "t_strict!(\""] {
        let mut start = 0;
        while let Some(pos) = source[start..].find(pattern) {
            let key_start = start + pos + pattern.len();
            if let Some(end) = source[key_start..].find('"') {
                let key = &source[key_start..key_start + end];
                if !key.is_empty() && !keys.contains(&key.to_string()) {
                    keys.push(key.to_string());
                }
            }
            start = key_start;
        }
    }
    keys
}

impl I18n {
    /// Generate locale-prefixed alternate URLs for SEO `<link rel="alternate">` tags.
    pub fn alternate_links(&self, path: &str) -> Vec<(String, String)> {
        self.supported_locales
            .iter()
            .map(|loc| (loc.clone(), i18n_path(loc, path)))
            .collect()
    }

    /// Generate `<link rel="alternate" hreflang="...">` HTML tags with proper attribute/URL escaping.
    pub fn alternate_link_tags(&self, path: &str, base_url: &str) -> String {
        let base_trimmed = base_url.trim_end_matches('/');
        let mut html = String::new();
        for (loc, loc_path) in self.alternate_links(path) {
            let safe_loc = crate::escape::escape_attribute(&loc);
            let full_url = format!("{base_trimmed}{loc_path}");
            let safe_href = crate::escape::escape_url(&full_url).unwrap_or_default();
            if !safe_href.is_empty() {
                html.push_str(&format!(
                    r#"<link rel="alternate" hreflang="{safe_loc}" href="{safe_href}" />"#
                ));
                html.push('\n');
            }
        }
        // x-default
        let norm_path = if path.starts_with('/') || path.is_empty() {
            path.to_string()
        } else {
            format!("/{path}")
        };
        let default_url = format!("{base_trimmed}{norm_path}");
        if let Some(safe_default) = crate::escape::escape_url(&default_url) {
            html.push_str(&format!(
                r#"<link rel="alternate" hreflang="x-default" href="{safe_default}" />"#
            ));
        }
        html
    }

    /// List all keys that exist in the default locale but are missing in the given locale.
    pub fn missing_keys(&self, locale: &str) -> Vec<String> {
        let default_keys = self
            .dictionary
            .get(&self.default_locale)
            .map(|m| m.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();

        let locale_map = self.dictionary.get(locale);

        default_keys
            .into_iter()
            .filter(|k| locale_map.map(|m| !m.contains_key(k)).unwrap_or(true))
            .collect()
    }

    /// Return the total number of translation keys across all locales.
    pub fn total_keys(&self) -> usize {
        self.dictionary.values().map(|m| m.len()).sum()
    }

    /// ICU-style plural selection with cardinal rules for common languages.
    ///
    /// Unlike `plural()`, this uses CLDR-based plural categories:
    /// `zero`, `one`, `two`, `few`, `many`, `other`.
    pub fn plural_icu(
        &self,
        locale: &str,
        count: usize,
        key_prefix: &str,
        params: &[(&str, &str)],
    ) -> String {
        let category = icu_plural_category(locale, count);
        let target_key = format!("{key_prefix}_{category}");

        // Fallback chain: exact category → "other"
        let mut all_params = params.to_vec();
        let count_str = count.to_string();
        all_params.push(("count", &count_str));

        if self.has_key(locale, &target_key) {
            self.translate(locale, &target_key, &all_params)
        } else {
            let fallback = format!("{key_prefix}_other");
            self.translate(locale, &fallback, &all_params)
        }
    }
}

/// Determine the ICU/CLDR plural category for a count in a given locale.
///
/// Implements a subset of CLDR plural rules for the most common languages.
fn icu_plural_category(locale: &str, count: usize) -> &'static str {
    let lang = locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_lowercase();

    match lang.as_str() {
        // Languages with one/other (English, German, Dutch, etc.)
        "en" | "de" | "nl" | "it" | "es" | "pt" | "sv" | "da" | "no" | "nb" | "nn" | "fi"
        | "hu" | "tr" | "el" | "bg" | "ca" | "eu" | "gl" => match count {
            1 => "one",
            _ => "other",
        },
        // French: 0 and 1 are singular
        "fr" => match count {
            0 | 1 => "one",
            _ => "other",
        },
        // Arabic: zero/one/two/few/many/other
        "ar" => match count {
            0 => "zero",
            1 => "one",
            2 => "two",
            3..=10 => "few",
            11..=99 => "many",
            _ => "other",
        },
        // Polish, Russian, Ukrainian, etc.: one/few/many/other
        "pl" | "ru" | "uk" | "hr" | "sr" | "bs" => {
            let mod10 = count % 10;
            let mod100 = count % 100;
            if count == 1 {
                "one"
            } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                "few"
            } else if mod10 == 0 || (5..=9).contains(&mod10) || (11..=14).contains(&mod100) {
                "many"
            } else {
                "other"
            }
        }
        // Japanese, Chinese, Korean, Thai, Vietnamese: no plural forms
        "ja" | "zh" | "ko" | "th" | "vi" | "id" | "ms" => "other",
        // Default: English-like
        _ => match count {
            1 => "one",
            _ => "other",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_i18n_translation_and_fallback() {
        let i18n = I18n::new("en")
            .supported_locales(["en", "fr"])
            .add_translation("en", "welcome", "Welcome, {name}!")
            .add_translation("fr", "welcome", "Bienvenue, {name} !")
            .add_translation("en", "only_in_en", "Only English");

        // French translation with interpolation
        let fr_msg = i18n.translate("fr", "welcome", &[("name", "Alice")]);
        assert_eq!(fr_msg, "Bienvenue, Alice !");

        // Fallback to default English
        let fallback_msg = i18n.t("fr", "only_in_en");
        assert_eq!(fallback_msg, "Only English");

        // Missing key returns the key itself
        let missing = i18n.t("fr", "unknown_key");
        assert_eq!(missing, "unknown_key");
    }

    #[test]
    fn test_locale_resolution() {
        let i18n = I18n::new("en").supported_locales(["en", "fr", "es"]);

        let resolved = i18n.resolve_locale(Some("fr-FR,fr;q=0.9,en;q=0.8"), None);
        assert_eq!(resolved, "fr");

        let pref = i18n.resolve_locale(Some("fr-FR,fr;q=0.9"), Some("es"));
        assert_eq!(pref, "es");

        let default_res = i18n.resolve_locale(Some("zh-CN,zh;q=0.9"), None);
        assert_eq!(default_res, "en");
    }

    #[test]
    fn test_pluralization() {
        let i18n = I18n::new("en")
            .supported_locales(["en"])
            .add_translation("en", "items_zero", "No items")
            .add_translation("en", "items_one", "1 item")
            .add_translation("en", "items_other", "{count} items");

        assert_eq!(i18n.plural("en", 0, "items", &[]), "No items");
        assert_eq!(i18n.plural("en", 1, "items", &[]), "1 item");
        assert_eq!(i18n.plural("en", 5, "items", &[]), "5 items");
    }

    #[test]
    fn test_load_catalog_str() {
        let catalog = r#"
        # Greeting translations
        app.title = Yav Web Framework
        app.description : Build modern apps with Rust
        user.greeting = Hello, {name}!
        "#;

        let i18n = I18n::new("en").load_catalog_str("en", catalog);

        assert_eq!(i18n.t("en", "app.title"), "Yav Web Framework");
        assert_eq!(
            i18n.t("en", "app.description"),
            "Build modern apps with Rust"
        );
        assert_eq!(
            i18n.translate("en", "user.greeting", &[("name", "Bob")]),
            "Hello, Bob!"
        );
    }

    #[test]
    fn test_cldr_plurals_and_locale_formatting() {
        assert_eq!(cldr_plural_category("fr", 0), PluralCategory::One);
        assert_eq!(cldr_plural_category("fr", 2), PluralCategory::Other);
        assert_eq!(cldr_plural_category("ru", 1), PluralCategory::One);
        assert_eq!(cldr_plural_category("ru", 3), PluralCategory::Few);
        assert_eq!(cldr_plural_category("ru", 5), PluralCategory::Many);
        assert_eq!(cldr_plural_category("ar", 0), PluralCategory::Zero);
        assert_eq!(cldr_plural_category("ar", 2), PluralCategory::Two);
        assert_eq!(cldr_plural_category("ar", 5), PluralCategory::Few);
        assert_eq!(cldr_plural_category("ja", 1), PluralCategory::Other);

        let i18n = I18n::new("ru")
            .add_translation("ru", "files_one", "{count} файл")
            .add_translation("ru", "files_few", "{count} файла")
            .add_translation("ru", "files_many", "{count} файлов");
        assert_eq!(i18n.plural_cldr("ru", 1, "files", &[]), "1 файл");
        assert_eq!(i18n.plural_cldr("ru", 2, "files", &[]), "2 файла");
        assert_eq!(i18n.plural_cldr("ru", 5, "files", &[]), "5 файлов");

        assert_eq!(format_number("en-US", 1234567.89, 2), "1,234,567.89");
        assert_eq!(
            format_number("fr-FR", 1234567.89, 2),
            "1\u{00A0}234\u{00A0}567,89"
        );
        assert_eq!(format_currency("en-US", 42.5, "USD"), "$42.50");
        assert_eq!(format_currency("fr-FR", 42.5, "EUR"), "42,50\u{00A0}€");
        assert_eq!(format_date_iso("fr-FR", "2026-12-21"), "21/12/2026");
        assert_eq!(format_date_iso("de-DE", "2026-12-21"), "21.12.2026");
        assert_eq!(format_date_iso("en-US", "2026-12-21"), "Dec 21, 2026");
    }

    #[test]
    fn test_v03_locale_grouping_ordinals_and_3dec_currencies() {
        assert_eq!(format_number("de-CH", 1234567.89, 2), "1'234'567.89");
        assert_eq!(format_number("en-IN", 12345678.5, 1), "1,23,45,678.5");
        assert_eq!(format_currency("en-US", 12.345, "BHD"), "12.345 BHD");
        assert_eq!(format_ordinal("en", 1), "1st");
        assert_eq!(format_ordinal("en", 12), "12th");
        assert_eq!(format_ordinal("fr", 1), "1er");
        assert_eq!(format_ordinal("fr", 3), "3e");
    }
}
