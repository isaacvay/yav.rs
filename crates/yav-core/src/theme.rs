//! Design tokens, theming, and CSS-in-Rust utilities.
//!
//! Provides a compile-time design token system that generates CSS custom
//! properties and optional Tailwind configuration. Supports light/dark mode
//! and component variant patterns.
//!
//! # Example
//! ```rust,ignore
//! use yav_core::theme::*;
//!
//! let theme = DesignTokens::new()
//!     .color("primary", "#3182ce")
//!     .color("primary-dark", "#2c5282")
//!     .spacing("sm", "0.5rem")
//!     .spacing("md", "1rem")
//!     .font("sans", "system-ui, -apple-system, sans-serif")
//!     .radius("default", "0.375rem");
//!
//! // Generate CSS custom properties
//! let css = theme.to_css();
//! // -> :root { --color-primary: #3182ce; --spacing-sm: 0.5rem; ... }
//! ```

use std::collections::BTreeMap;

/// A collection of design tokens organized by category.
#[derive(Debug, Clone, Default)]
pub struct DesignTokens {
    pub colors: BTreeMap<String, String>,
    pub spacing: BTreeMap<String, String>,
    pub fonts: BTreeMap<String, String>,
    pub radii: BTreeMap<String, String>,
    pub shadows: BTreeMap<String, String>,
    pub breakpoints: BTreeMap<String, String>,
    pub transitions: BTreeMap<String, String>,
    /// Dark-mode color overrides.
    pub dark_colors: BTreeMap<String, String>,
    /// Custom tokens (arbitrary category).
    pub custom: BTreeMap<String, BTreeMap<String, String>>,
}

impl DesignTokens {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a color token.
    #[must_use]
    pub fn color(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.colors.insert(name.into(), value.into());
        self
    }

    /// Add a dark-mode color override.
    #[must_use]
    pub fn dark_color(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.dark_colors.insert(name.into(), value.into());
        self
    }

    /// Add a spacing token.
    #[must_use]
    pub fn spacing(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.spacing.insert(name.into(), value.into());
        self
    }

    /// Add a font family token.
    #[must_use]
    pub fn font(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.fonts.insert(name.into(), value.into());
        self
    }

    /// Add a border radius token.
    #[must_use]
    pub fn radius(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.radii.insert(name.into(), value.into());
        self
    }

    /// Add a box shadow token.
    #[must_use]
    pub fn shadow(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.shadows.insert(name.into(), value.into());
        self
    }

    /// Add a breakpoint token.
    #[must_use]
    pub fn breakpoint(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.breakpoints.insert(name.into(), value.into());
        self
    }

    /// Add a transition token.
    #[must_use]
    pub fn transition(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.transitions.insert(name.into(), value.into());
        self
    }

    /// Add a custom category token.
    #[must_use]
    pub fn custom(
        mut self,
        category: impl Into<String>,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.custom
            .entry(category.into())
            .or_default()
            .insert(name.into(), value.into());
        self
    }

    /// Generate CSS custom properties (`:root` block).
    pub fn to_css(&self) -> String {
        let mut css = String::from(":root {\n");

        for (name, val) in &self.colors {
            css.push_str(&format!("  --color-{name}: {val};\n"));
        }
        for (name, val) in &self.spacing {
            css.push_str(&format!("  --spacing-{name}: {val};\n"));
        }
        for (name, val) in &self.fonts {
            css.push_str(&format!("  --font-{name}: {val};\n"));
        }
        for (name, val) in &self.radii {
            css.push_str(&format!("  --radius-{name}: {val};\n"));
        }
        for (name, val) in &self.shadows {
            css.push_str(&format!("  --shadow-{name}: {val};\n"));
        }
        for (name, val) in &self.transitions {
            css.push_str(&format!("  --transition-{name}: {val};\n"));
        }
        for (name, val) in &self.breakpoints {
            css.push_str(&format!("  --breakpoint-{name}: {val};\n"));
        }
        for (category, tokens) in &self.custom {
            for (name, val) in tokens {
                css.push_str(&format!("  --{category}-{name}: {val};\n"));
            }
        }

        css.push_str("}\n");

        // Dark mode overrides
        if !self.dark_colors.is_empty() {
            css.push_str("\n@media (prefers-color-scheme: dark) {\n  :root {\n");
            for (name, val) in &self.dark_colors {
                css.push_str(&format!("    --color-{name}: {val};\n"));
            }
            css.push_str("  }\n}\n");

            // Also support [data-theme="dark"] attribute for runtime toggle
            css.push_str("\n[data-theme=\"dark\"] {\n");
            for (name, val) in &self.dark_colors {
                css.push_str(&format!("  --color-{name}: {val};\n"));
            }
            css.push_str("}\n");
        }

        css
    }

    /// Generate a Tailwind CSS v3+ config extend block (strict valid JSON, no trailing commas).
    pub fn to_tailwind_extend(&self) -> String {
        let mut root = serde_json::Map::new();
        let insert_section = |root: &mut serde_json::Map<String, serde_json::Value>,
                              key: &str,
                              prefix: &str,
                              map: &BTreeMap<String, String>| {
            if !map.is_empty() {
                let mut sec = serde_json::Map::new();
                for name in map.keys() {
                    sec.insert(
                        name.clone(),
                        serde_json::Value::String(format!("var(--{prefix}-{name})")),
                    );
                }
                root.insert(key.to_string(), serde_json::Value::Object(sec));
            }
        };
        insert_section(&mut root, "colors", "color", &self.colors);
        insert_section(&mut root, "spacing", "spacing", &self.spacing);
        insert_section(&mut root, "fontFamily", "font", &self.fonts);
        insert_section(&mut root, "borderRadius", "radius", &self.radii);
        insert_section(&mut root, "boxShadow", "shadow", &self.shadows);
        insert_section(&mut root, "screens", "breakpoint", &self.breakpoints);
        serde_json::to_string_pretty(&serde_json::Value::Object(root))
            .unwrap_or_else(|_| "{}".to_string())
    }

    /// Return the total number of defined tokens.
    pub fn token_count(&self) -> usize {
        self.colors.len()
            + self.spacing.len()
            + self.fonts.len()
            + self.radii.len()
            + self.shadows.len()
            + self.breakpoints.len()
            + self.transitions.len()
            + self.dark_colors.len()
            + self.custom.values().map(|c| c.len()).sum::<usize>()
    }
}

/// Scoped CSS style builder for component-level styling.
///
/// Generates a unique class name and scoped CSS block.
#[derive(Debug, Clone)]
pub struct ScopedStyle {
    pub class_name: String,
    pub rules: Vec<(String, String)>,
}

impl ScopedStyle {
    /// Create a new scoped style with a component-specific class name.
    pub fn new(component_name: &str) -> Self {
        // Simple hash for uniqueness
        let hash: u32 = component_name
            .bytes()
            .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
        Self {
            class_name: format!("yav-{component_name}-{hash:x}"),
            rules: Vec::new(),
        }
    }

    /// Add a CSS property-value pair.
    #[must_use]
    pub fn prop(mut self, property: impl Into<String>, value: impl Into<String>) -> Self {
        self.rules.push((property.into(), value.into()));
        self
    }

    /// Generate the CSS block.
    pub fn to_css(&self) -> String {
        let mut css = format!(".{} {{\n", self.class_name);
        for (prop, val) in &self.rules {
            css.push_str(&format!("  {prop}: {val};\n"));
        }
        css.push_str("}\n");
        css
    }

    /// Return the class name to apply to the element.
    pub fn class(&self) -> &str {
        &self.class_name
    }
}

/// Component variant builder for systematic variant styling.
///
/// # Example
/// ```rust,ignore
/// let button = ComponentVariants::new("btn")
///     .variant("primary", "background: var(--color-primary); color: white;")
///     .variant("ghost", "background: transparent; border: 1px solid currentColor;")
///     .variant("destructive", "background: var(--color-danger); color: white;")
///     .size("sm", "padding: 0.25rem 0.5rem; font-size: 0.875rem;")
///     .size("md", "padding: 0.5rem 1rem; font-size: 1rem;")
///     .size("lg", "padding: 0.75rem 1.5rem; font-size: 1.125rem;");
/// ```
#[derive(Debug, Clone, Default)]
pub struct ComponentVariants {
    pub base_class: String,
    pub variants: BTreeMap<String, String>,
    pub sizes: BTreeMap<String, String>,
}

impl ComponentVariants {
    pub fn new(base_class: impl Into<String>) -> Self {
        Self {
            base_class: base_class.into(),
            ..Default::default()
        }
    }

    /// Add a visual variant (e.g. "primary", "ghost").
    #[must_use]
    pub fn variant(mut self, name: impl Into<String>, css: impl Into<String>) -> Self {
        self.variants.insert(name.into(), css.into());
        self
    }

    /// Add a size variant (e.g. "sm", "md", "lg").
    #[must_use]
    pub fn size(mut self, name: impl Into<String>, css: impl Into<String>) -> Self {
        self.sizes.insert(name.into(), css.into());
        self
    }

    /// Generate CSS for all variants.
    pub fn to_css(&self) -> String {
        let mut css = String::new();
        for (name, rules) in &self.variants {
            css.push_str(&format!(
                ".{base}--{name} {{ {rules} }}\n",
                base = self.base_class
            ));
        }
        for (name, rules) in &self.sizes {
            css.push_str(&format!(
                ".{base}--{name} {{ {rules} }}\n",
                base = self.base_class
            ));
        }
        css
    }

    /// Get the CSS class for a specific variant + size combination.
    pub fn class(&self, variant: &str, size: &str) -> String {
        format!(
            "{base} {base}--{variant} {base}--{size}",
            base = self.base_class
        )
    }
}

/// Dark/light mode toggle script for client-side theme switching.
pub const THEME_TOGGLE_SCRIPT: &str = r#"
<script>
(function() {
    var stored = null;
    try { stored = localStorage.getItem('yav-theme'); } catch (_) {}
    var theme = stored ||
        (window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
    document.documentElement.setAttribute('data-theme', theme);
    document.documentElement.classList.toggle('dark', theme === 'dark');
    window.__yavToggleTheme = function() {
        var current = document.documentElement.getAttribute('data-theme');
        var next = current === 'dark' ? 'light' : 'dark';
        document.documentElement.setAttribute('data-theme', next);
        document.documentElement.classList.toggle('dark', next === 'dark');
        try { localStorage.setItem('yav-theme', next); } catch (_) {}
        document.dispatchEvent(new CustomEvent('yav:theme-change', { detail: next }));
    };
})();
</script>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_design_tokens_css_generation() {
        let theme = DesignTokens::new()
            .color("primary", "#3182ce")
            .color("danger", "#e53e3e")
            .spacing("sm", "0.5rem")
            .font("sans", "system-ui, sans-serif")
            .radius("default", "0.375rem");

        let css = theme.to_css();
        assert!(css.contains("--color-primary: #3182ce;"));
        assert!(css.contains("--spacing-sm: 0.5rem;"));
        assert!(css.contains("--font-sans: system-ui, sans-serif;"));
        assert!(css.contains("--radius-default: 0.375rem;"));
        assert_eq!(theme.token_count(), 5);
    }

    #[test]
    fn test_dark_mode_tokens() {
        let theme = DesignTokens::new()
            .color("bg", "#ffffff")
            .dark_color("bg", "#1a1a2e");

        let css = theme.to_css();
        assert!(css.contains("--color-bg: #ffffff;"));
        assert!(css.contains("prefers-color-scheme: dark"));
        assert!(css.contains("--color-bg: #1a1a2e;"));
        assert!(css.contains("[data-theme=\"dark\"]"));
    }

    #[test]
    fn test_scoped_style() {
        let style = ScopedStyle::new("button")
            .prop("background", "var(--color-primary)")
            .prop("color", "white");

        assert!(style.class().starts_with("yav-button-"));
        let css = style.to_css();
        assert!(css.contains("background: var(--color-primary);"));
    }

    #[test]
    fn test_component_variants() {
        let btn = ComponentVariants::new("btn")
            .variant("primary", "background: blue; color: white;")
            .size("sm", "padding: 0.25rem;");

        let css = btn.to_css();
        assert!(css.contains(".btn--primary"));
        assert!(css.contains(".btn--sm"));

        let class = btn.class("primary", "sm");
        assert!(class.contains("btn--primary"));
        assert!(class.contains("btn--sm"));
    }

    #[test]
    fn test_tailwind_extend() {
        let theme = DesignTokens::new()
            .color("primary", "#3182ce")
            .spacing("md", "1rem");

        let tw = theme.to_tailwind_extend();
        assert!(tw.contains("\"primary\": \"var(--color-primary)\""));
        assert!(tw.contains("\"md\": \"var(--spacing-md)\""));
    }
}
