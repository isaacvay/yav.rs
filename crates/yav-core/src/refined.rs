//! Refined domain newtypes with unified validation and OpenAPI constraint metadata.
//!
//! Enforces domain invariants right at the type boundary (`FromStr`, `TryFrom`,
//! `from_json_value`, `#[server]` handlers) instead of repeating ad-hoc checks
//! across routes. Zero extra dependencies beyond `serde_json`.

use std::fmt;
use std::str::FromStr;

use serde_json::{json, Map, Value};

/// Validation error returned when a raw value violates a refined type constraint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinementError {
    pub type_name: &'static str,
    pub message: String,
}

impl RefinementError {
    #[must_use]
    pub fn new(type_name: &'static str, message: impl Into<String>) -> Self {
        Self {
            type_name,
            message: message.into(),
        }
    }
}

impl fmt::Display for RefinementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.type_name, self.message)
    }
}

impl std::error::Error for RefinementError {}

/// JSON Schema / OpenAPI 3.1 metadata describing a refined type's constraint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedConstraint {
    pub json_type: &'static str,
    pub minimum: Option<i64>,
    pub maximum: Option<i64>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub pattern: Option<&'static str>,
}

impl RefinedConstraint {
    /// Convert this constraint into an OpenAPI 3.1 / JSON Schema object.
    #[must_use]
    pub fn to_json_schema(&self) -> Value {
        let mut map = Map::new();
        map.insert("type".to_string(), json!(self.json_type));
        if let Some(min) = self.minimum {
            map.insert("minimum".to_string(), json!(min));
        }
        if let Some(max) = self.maximum {
            map.insert("maximum".to_string(), json!(max));
        }
        if let Some(min_len) = self.min_length {
            map.insert("minLength".to_string(), json!(min_len));
        }
        if let Some(max_len) = self.max_length {
            map.insert("maxLength".to_string(), json!(max_len));
        }
        if let Some(pat) = self.pattern {
            map.insert("pattern".to_string(), json!(pat));
        }
        Value::Object(map)
    }
}

/// Trait implemented by refined domain types so validators and OpenAPI generators
/// share a single source of truth.
pub trait RefinedType: Sized {
    fn schema_constraint() -> RefinedConstraint;
    fn from_json_value(value: &Value) -> Result<Self, RefinementError>;
}

/// Integer constrained to the closed compile-time range `[MIN, MAX]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BoundedI64<const MIN: i64, const MAX: i64>(i64);

impl<const MIN: i64, const MAX: i64> BoundedI64<MIN, MAX> {
    pub const MIN_VALUE: i64 = MIN;
    pub const MAX_VALUE: i64 = MAX;

    pub fn new(value: i64) -> Result<Self, RefinementError> {
        if value < MIN || value > MAX {
            return Err(RefinementError::new(
                "BoundedI64",
                format!("value {value} must be in [{MIN}, {MAX}]"),
            ));
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl<const MIN: i64, const MAX: i64> RefinedType for BoundedI64<MIN, MAX> {
    fn schema_constraint() -> RefinedConstraint {
        RefinedConstraint {
            json_type: "integer",
            minimum: Some(MIN),
            maximum: Some(MAX),
            min_length: None,
            max_length: None,
            pattern: None,
        }
    }

    fn from_json_value(value: &Value) -> Result<Self, RefinementError> {
        let raw = value
            .as_i64()
            .ok_or_else(|| RefinementError::new("BoundedI64", "expected JSON integer"))?;
        Self::new(raw)
    }
}

impl<const MIN: i64, const MAX: i64> FromStr for BoundedI64<MIN, MAX> {
    type Err = RefinementError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let raw = s
            .trim()
            .parse::<i64>()
            .map_err(|e| RefinementError::new("BoundedI64", format!("invalid integer: {e}")))?;
        Self::new(raw)
    }
}

/// Percentage integer constrained to `0..=100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Percentage(u8);

impl Percentage {
    pub fn new(value: u8) -> Result<Self, RefinementError> {
        if value > 100 {
            return Err(RefinementError::new(
                "Percentage",
                format!("value {value} must be in [0, 100]"),
            ));
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl RefinedType for Percentage {
    fn schema_constraint() -> RefinedConstraint {
        RefinedConstraint {
            json_type: "integer",
            minimum: Some(0),
            maximum: Some(100),
            min_length: None,
            max_length: None,
            pattern: None,
        }
    }

    fn from_json_value(value: &Value) -> Result<Self, RefinementError> {
        let raw = value
            .as_u64()
            .ok_or_else(|| RefinementError::new("Percentage", "expected JSON integer"))?;
        let byte = u8::try_from(raw)
            .map_err(|_| RefinementError::new("Percentage", "value out of u8 range"))?;
        Self::new(byte)
    }
}

impl FromStr for Percentage {
    type Err = RefinementError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let raw = s
            .trim()
            .parse::<u8>()
            .map_err(|e| RefinementError::new("Percentage", format!("invalid integer: {e}")))?;
        Self::new(raw)
    }
}

/// Trimmed string guaranteed to contain at least one non-whitespace character.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NonEmptyString(String);

impl NonEmptyString {
    pub fn new(raw: impl Into<String>) -> Result<Self, RefinementError> {
        let trimmed = raw.into().trim().to_string();
        if trimmed.is_empty() {
            return Err(RefinementError::new(
                "NonEmptyString",
                "value must not be empty or whitespace-only",
            ));
        }
        Ok(Self(trimmed))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_inner(self) -> String {
        self.0
    }
}

impl RefinedType for NonEmptyString {
    fn schema_constraint() -> RefinedConstraint {
        RefinedConstraint {
            json_type: "string",
            minimum: None,
            maximum: None,
            min_length: Some(1),
            max_length: None,
            pattern: None,
        }
    }

    fn from_json_value(value: &Value) -> Result<Self, RefinementError> {
        let s = value
            .as_str()
            .ok_or_else(|| RefinementError::new("NonEmptyString", "expected JSON string"))?;
        Self::new(s)
    }
}

impl FromStr for NonEmptyString {
    type Err = RefinementError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for NonEmptyString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// URL-safe lowercase slug matching `^[a-z0-9]+(?:-[a-z0-9]+)*$` (max 128 chars).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slug(String);

impl Slug {
    pub const MAX_LEN: usize = 128;

    pub fn new(raw: impl AsRef<str>) -> Result<Self, RefinementError> {
        let s = raw.as_ref();
        if s.is_empty() || s.len() > Self::MAX_LEN {
            return Err(RefinementError::new(
                "Slug",
                format!("length must be in [1, {}]", Self::MAX_LEN),
            ));
        }
        if s.starts_with('-') || s.ends_with('-') || s.contains("--") {
            return Err(RefinementError::new(
                "Slug",
                "slug cannot start/end with '-' or contain '--'",
            ));
        }
        if !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(RefinementError::new(
                "Slug",
                "slug may only contain lowercase ASCII letters, digits, and '-'",
            ));
        }
        Ok(Self(s.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl RefinedType for Slug {
    fn schema_constraint() -> RefinedConstraint {
        RefinedConstraint {
            json_type: "string",
            minimum: None,
            maximum: None,
            min_length: Some(1),
            max_length: Some(Self::MAX_LEN),
            pattern: Some("^[a-z0-9]+(?:-[a-z0-9]+)*$"),
        }
    }

    fn from_json_value(value: &Value) -> Result<Self, RefinementError> {
        let s = value
            .as_str()
            .ok_or_else(|| RefinementError::new("Slug", "expected JSON string"))?;
        Self::new(s)
    }
}

impl FromStr for Slug {
    type Err = RefinementError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for Slug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Practically validated email address (no whitespace/control chars, valid local & domain parts).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EmailAddr(String);

impl EmailAddr {
    pub fn new(raw: impl AsRef<str>) -> Result<Self, RefinementError> {
        let s = raw.as_ref().trim();
        if s.len() < 5 || s.len() > 254 {
            return Err(RefinementError::new(
                "EmailAddr",
                "length must be in [5, 254]",
            ));
        }
        if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(RefinementError::new(
                "EmailAddr",
                "must not contain whitespace or control characters",
            ));
        }
        let Some((local, domain)) = s.split_once('@') else {
            return Err(RefinementError::new("EmailAddr", "missing '@' separator"));
        };
        if local.is_empty() || domain.contains('@') || domain.len() < 3 {
            return Err(RefinementError::new("EmailAddr", "invalid address format"));
        }
        let Some((label, tld)) = domain.rsplit_once('.') else {
            return Err(RefinementError::new("EmailAddr", "domain must contain '.'"));
        };
        if label.is_empty() || tld.len() < 2 || domain.starts_with('.') || domain.contains("..") {
            return Err(RefinementError::new("EmailAddr", "invalid domain part"));
        }
        Ok(Self(s.to_ascii_lowercase()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl RefinedType for EmailAddr {
    fn schema_constraint() -> RefinedConstraint {
        RefinedConstraint {
            json_type: "string",
            minimum: None,
            maximum: None,
            min_length: Some(5),
            max_length: Some(254),
            pattern: Some("^[^\\s@]+@[^\\s@]+\\.[^\\s@]{2,}$"),
        }
    }

    fn from_json_value(value: &Value) -> Result<Self, RefinementError> {
        let s = value
            .as_str()
            .ok_or_else(|| RefinementError::new("EmailAddr", "expected JSON string"))?;
        Self::new(s)
    }
}

impl FromStr for EmailAddr {
    type Err = RefinementError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for EmailAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Safe relative path preventing traversal (`..`), absolute paths, backslashes, and null bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SafeRelativePath(String);

impl SafeRelativePath {
    pub fn new(raw: impl AsRef<str>) -> Result<Self, RefinementError> {
        let s = raw.as_ref();
        if s.is_empty() || s.contains('\0') || s.contains('\\') || s.starts_with('/') {
            return Err(RefinementError::new(
                "SafeRelativePath",
                "path must be non-empty, relative, and contain no '\\' or NUL",
            ));
        }
        for seg in s.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(RefinementError::new(
                    "SafeRelativePath",
                    "path segments cannot be empty, '.', or '..'",
                ));
            }
        }
        Ok(Self(s.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl RefinedType for SafeRelativePath {
    fn schema_constraint() -> RefinedConstraint {
        RefinedConstraint {
            json_type: "string",
            minimum: None,
            maximum: None,
            min_length: Some(1),
            max_length: None,
            pattern: Some("^(?!/)(?!.*(?:^|/)\\.\\.(?:/|$))[A-Za-z0-9._-]+(?:/[A-Za-z0-9._-]+)*$"),
        }
    }

    fn from_json_value(value: &Value) -> Result<Self, RefinementError> {
        let s = value
            .as_str()
            .ok_or_else(|| RefinementError::new("SafeRelativePath", "expected JSON string"))?;
        Self::new(s)
    }
}

impl FromStr for SafeRelativePath {
    type Err = RefinementError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl fmt::Display for SafeRelativePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Month = BoundedI64<1, 12>;

    #[test]
    fn bounded_and_percentage_enforce_ranges_and_json_schema() {
        assert_eq!(Month::new(1).unwrap().get(), 1);
        assert_eq!(Month::from_str("12").unwrap().get(), 12);
        assert!(Month::new(0).is_err());
        assert!(Month::new(13).is_err());
        assert!(Month::from_json_value(&json!(13)).is_err());
        assert_eq!(Month::from_json_value(&json!(6)).unwrap().get(), 6);
        let schema = Month::schema_constraint().to_json_schema();
        assert_eq!(schema["type"], "integer");
        assert_eq!(schema["minimum"], 1);
        assert_eq!(schema["maximum"], 12);

        assert!(Percentage::new(0).is_ok());
        assert!(Percentage::new(100).is_ok());
        assert!(Percentage::new(101).is_err());
        assert!(Percentage::from_json_value(&json!(101)).is_err());
    }

    #[test]
    fn string_refined_types_reject_invalid_inputs() {
        assert_eq!(NonEmptyString::new("  hello  ").unwrap().as_str(), "hello");
        assert!(NonEmptyString::new("   ").is_err());

        assert!(Slug::new("hello-world-2").is_ok());
        assert!(Slug::new("-bad").is_err());
        assert!(Slug::new("bad--slug").is_err());
        assert!(Slug::new("Bad").is_err());

        assert_eq!(
            EmailAddr::new("Alice@Example.COM").unwrap().as_str(),
            "alice@example.com"
        );
        assert!(EmailAddr::new("not-an-email").is_err());
        assert!(EmailAddr::new("a@b\r\n.com").is_err());

        assert!(SafeRelativePath::new("assets/img/logo.png").is_ok());
        assert!(SafeRelativePath::new("../secret").is_err());
        assert!(SafeRelativePath::new("/etc/passwd").is_err());
        assert!(SafeRelativePath::new(r"a\b").is_err());
        assert!(SafeRelativePath::new("a//b").is_err());
    }
}
