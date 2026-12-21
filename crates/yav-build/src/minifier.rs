//! Zero-Dependency CSS and HTML Minifier for Production Builds.
//!
//! Strips comments, collapses redundant whitespace, and shrinks CSS/HTML payloads
//! before Brotli/Gzip pre-compression while preserving `<pre>`, `<code>`, `<script>`,
//! and `<textarea>` whitespace semantics.

/// Strip CSS `/* ... */` comments while preserving comment-like text inside quoted strings.
fn strip_css_comments_preserve_strings(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let chars: Vec<char> = css.chars().collect();
    let mut i = 0;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Minify a CSS stylesheet string by removing `/* ... */` comments and collapsing whitespace.
pub fn minify_css(css: &str) -> String {
    let no_comments = strip_css_comments_preserve_strings(css);

    let mut out = String::with_capacity(no_comments.len());
    let mut prev_space = false;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    let mut in_block: usize = 0;
    let mut paren_stack: Vec<bool> = Vec::new();

    for ch in no_comments.chars() {
        if let Some(q) = in_quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }

        if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
            if prev_space
                && !out.is_empty()
                && !out.ends_with(['{', '}', ':', ';', ',', '>', '(', ' '])
            {
                out.push(' ');
            }
            out.push(ch);
            prev_space = false;
            continue;
        }

        if ch.is_whitespace() {
            prev_space = true;
            continue;
        }

        // Track CSS math function nesting: calc(...), min(...), max(...), clamp(...),
        // keeping `calc` scope active even around inner parentheses such as `var(--x)`.
        if ch == '(' {
            if prev_space
                && !out.is_empty()
                && !out.ends_with(['{', '}', ':', ';', ',', '>', '(', ' '])
            {
                out.push(' ');
            }
            let is_math_fn = out.ends_with("calc")
                || out.ends_with("min")
                || out.ends_with("max")
                || out.ends_with("clamp");
            paren_stack.push(is_math_fn);
            out.push(ch);
            prev_space = false;
            continue;
        }

        if ch == ')' {
            paren_stack.pop();
            out.push(ch);
            prev_space = false;
            continue;
        }

        // Inside calc(), CSS specifications strictly require spaces around '+' and '-' binary operators
        let in_math_fn = paren_stack.iter().any(|&is_math| is_math);
        if in_math_fn
            && (ch == '+' || ch == '-')
            && out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '%' || c == ')')
        {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            out.push(ch);
            out.push(' ');
            prev_space = false;
            continue;
        }

        if matches!(ch, '{' | '}' | ':' | ';' | ',' | '>') {
            if ch == '{' {
                in_block += 1;
            } else if ch == '}' {
                in_block = in_block.saturating_sub(1);
                if out.ends_with(';') {
                    out.pop();
                }
            } else if ch == ':'
                && in_block == 0
                && prev_space
                && !out.is_empty()
                && !out.ends_with(['{', '}', ',', '>', '(', ' '])
            {
                // Preserve space before ':' in CSS selectors (e.g. '.parent :first-child')
                out.push(' ');
            }
            out.push(ch);
            prev_space = false;
        } else {
            if prev_space
                && !out.is_empty()
                && !out.ends_with(['{', '}', ':', ';', ',', '>', '(', ' '])
            {
                out.push(' ');
            }
            out.push(ch);
            prev_space = false;
        }
    }

    out
}

fn is_tag_match(preview: &str, tag_name: &str) -> bool {
    if !preview.starts_with(tag_name) {
        return false;
    }
    match preview.as_bytes().get(tag_name.len()) {
        Some(&b) => b.is_ascii_whitespace() || b == b'>' || b == b'/',
        None => true,
    }
}

/// Minify an HTML document string by stripping `<!-- ... -->` comments and collapsing
/// inter-tag whitespace outside `<pre>`, `<code>`, `<textarea>`, `<script>`, and `<style>`.
pub fn minify_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut prev_space = false;
    let mut preserve_depth: usize = 0;
    let mut rawtext_tag: Option<&'static str> = None;
    let chars: Vec<char> = html.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        // Strip HTML comments only outside rawtext/preformatted blocks
        if preserve_depth == 0
            && rawtext_tag.is_none()
            && i + 3 < chars.len()
            && chars[i] == '<'
            && chars[i + 1] == '!'
            && chars[i + 2] == '-'
            && chars[i + 3] == '-'
        {
            i += 4;
            while i + 2 < chars.len()
                && !(chars[i] == '-' && chars[i + 1] == '-' && chars[i + 2] == '>')
            {
                i += 1;
            }
            i = (i + 3).min(chars.len());
            continue;
        }

        let was_preserved = preserve_depth > 0 || rawtext_tag.is_some();
        let ch = chars[i];
        if !was_preserved && ch.is_whitespace() {
            prev_space = true;
            i += 1;
            continue;
        }

        if prev_space {
            if !was_preserved && (!out.ends_with('>') || ch != '<') {
                out.push(' ');
            }
            prev_space = false;
        }

        if ch == '<' {
            let tag_preview: String = chars[i..(i + 14).min(chars.len())]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();

            if let Some(active_raw) = rawtext_tag {
                if let Some(rest) = tag_preview.strip_prefix("</") {
                    if is_tag_match(rest, active_raw) {
                        rawtext_tag = None;
                    }
                }
            } else if let Some(rest) = tag_preview.strip_prefix("</") {
                if is_tag_match(rest, "pre")
                    || is_tag_match(rest, "code")
                    || is_tag_match(rest, "textarea")
                {
                    preserve_depth = preserve_depth.saturating_sub(1);
                }
            } else if let Some(rest) = tag_preview.strip_prefix('<') {
                if is_tag_match(rest, "script") {
                    rawtext_tag = Some("script");
                } else if is_tag_match(rest, "style") {
                    rawtext_tag = Some("style");
                } else if is_tag_match(rest, "pre")
                    || is_tag_match(rest, "code")
                    || is_tag_match(rest, "textarea")
                {
                    preserve_depth += 1;
                }
            }
        }

        out.push(ch);
        i += 1;
    }

    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_minify_css_and_html() {
        let raw_css = "/* header */\n.card {\n  color: #fff;\n  padding: 16px;\n}\n";
        assert_eq!(minify_css(raw_css), ".card{color:#fff;padding:16px}");

        let utf8_css = "/* émojis */\n.btn::after {\n  content: '🚀';\n}\n";
        assert_eq!(minify_css(utf8_css), ".btn::after{content:'🚀'}");

        let raw_html = "<div>\n  <!-- comment -->\n  <h1>Hello</h1>\n  <pre>a   b</pre>\n  <script>\n    // do not break\n    let x = 1;\n  </script>\n  <preview>preserved</preview>\n</div>";
        let min_html = minify_html(raw_html);
        assert!(min_html.contains("<pre>a   b</pre>"));
        assert!(min_html.contains("<script>\n    // do not break\n    let x = 1;\n  </script>"));
        assert!(min_html.contains("<preview>preserved</preview>"));
    }

    #[test]
    fn test_minify_css_selectors_and_calc() {
        // Space before ':' in descendant combinator selector must be preserved
        let selector_css = ".container :first-child {\n  color: red;\n}\n";
        assert_eq!(
            minify_css(selector_css),
            ".container :first-child{color:red}"
        );

        // No space before ':' in pseudo-class attached to selector
        let pseudo_css = ".btn:hover {\n  opacity: 0.8;\n}\n";
        assert_eq!(minify_css(pseudo_css), ".btn:hover{opacity:0.8}");

        // Spaces around operators inside calc() must be preserved, including with nested var()
        let calc_css = ".box {\n  width: calc(100% - 20px);\n  height: calc(var(--h) - 10px);\n}\n@media screen and (min-width: 640px) {\n  .box { display: flex; }\n}\n";
        assert_eq!(
            minify_css(calc_css),
            ".box{width:calc(100% - 20px);height:calc(var(--h) - 10px)}@media screen and (min-width:640px){.box{display:flex}}"
        );
    }
}
