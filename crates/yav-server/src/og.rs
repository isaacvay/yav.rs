//! Dynamic OpenGraph Social Image Generator (`/_yav/og`).
//!
//! Provides `@vercel/og` / Next.js `ImageResponse` parity in pure Rust:
//! - Dynamically renders beautiful 1200x630 social share cards for Twitter, LinkedIn, and Facebook.
//! - Includes gradient backgrounds, decorative grid meshes, automatic multi-line title wrapping,
//!   brand badges, and metadata readouts.
//! - Emits `image/svg+xml; charset=utf-8` with `Cache-Control: public, max-age=31536000, immutable`
//!   and SHA-256 `ETag` headers for instant edge/CDN caching.
//!
//! ## Crawler Compatibility & Rasterization
//!
//! *Note:* Modern platforms render vector SVG cards directly. For legacy crawlers
//! requiring raster images, `format=png` renders a pure-Rust 1200x630 PNG card with
//! anti-aliased vector SDF glyphs (ASCII + Latin-1 accents), badge pills, wrapped
//! titles/subtitles, gradients, and grid styling with zero external font crates.

use axum::extract::Query;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Query parameters accepted by `/_yav/og?title=...&subtitle=...&badge=...&theme=...&format=svg|png`.
#[derive(Debug, Clone, Deserialize)]
pub struct OgImageParams {
    /// Main headline text (e.g. article title or product name).
    pub title: String,
    /// Optional subtitle or brief description.
    #[serde(default)]
    pub subtitle: Option<String>,
    /// Optional category or organization badge (e.g. "Blog", "Documentation", "v0.3.1").
    #[serde(default)]
    pub badge: Option<String>,
    /// Theme name (`"dark"`, `"indigo"`, `"emerald"`, `"sunset"`, `"minimal"`).
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Output format (`"svg"` or `"png"`).
    #[serde(default = "default_format")]
    pub format: String,
    /// Width in pixels (default 1200).
    #[serde(default = "default_width")]
    pub width: u32,
    /// Height in pixels (default 630).
    #[serde(default = "default_height")]
    pub height: u32,
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_format() -> String {
    "svg".to_string()
}

fn default_width() -> u32 {
    1200
}

fn default_height() -> u32 {
    630
}

/// Helper function to build an SVG OpenGraph image URL for a given title, subtitle, and badge.
pub fn og_image_url(title: &str, subtitle: Option<&str>, badge: Option<&str>) -> String {
    let mut url = format!("/_yav/og?title={}", urlencoding(title));
    if let Some(sub) = subtitle {
        url.push_str(&format!("&subtitle={}", urlencoding(sub)));
    }
    if let Some(b) = badge {
        url.push_str(&format!("&badge={}", urlencoding(b)));
    }
    url
}

/// Helper function to build a crawler-compatible raster PNG OpenGraph image URL (`format=png`).
pub fn og_image_png_url(title: &str, subtitle: Option<&str>, badge: Option<&str>) -> String {
    format!("{}&format=png", og_image_url(title, subtitle, badge))
}

fn urlencoding(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Render a 1200x630 SVG social card based on the given parameters.
pub fn generate_og_svg(params: &OgImageParams) -> String {
    let w = params.width.clamp(600, 2400);
    let h = params.height.clamp(315, 1260);

    let (bg_gradient, accent_color, badge_bg, text_color, subtext_color) =
        match params.theme.as_str() {
            "indigo" => (
                (
                    "rgba(15, 23, 42, 1)",
                    "rgba(30, 27, 75, 1)",
                    "rgba(99, 102, 241, 0.25)",
                ),
                "#818cf8",
                "rgba(99, 102, 241, 0.2)",
                "#f8fafc",
                "#cbd5e1",
            ),
            "emerald" => (
                (
                    "rgba(6, 78, 59, 1)",
                    "rgba(2, 44, 34, 1)",
                    "rgba(16, 185, 129, 0.25)",
                ),
                "#34d399",
                "rgba(16, 185, 129, 0.2)",
                "#f0fdf4",
                "#a7f3d0",
            ),
            "sunset" => (
                (
                    "rgba(30, 27, 75, 1)",
                    "rgba(67, 20, 7, 1)",
                    "rgba(244, 63, 94, 0.25)",
                ),
                "#fb7185",
                "rgba(244, 63, 94, 0.2)",
                "#fff1f2",
                "#fecdd3",
            ),
            "minimal" => (
                (
                    "rgba(248, 250, 252, 1)",
                    "rgba(241, 245, 249, 1)",
                    "rgba(148, 163, 184, 0.2)",
                ),
                "#0f172a",
                "rgba(15, 23, 42, 0.08)",
                "#0f172a",
                "#475569",
            ),
            _ => (
                // Default dark theme
                (
                    "rgba(9, 9, 11, 1)",
                    "rgba(24, 24, 27, 1)",
                    "rgba(99, 102, 241, 0.18)",
                ),
                "#a5b4fc",
                "rgba(255, 255, 255, 0.1)",
                "#ffffff",
                "#a1a1aa",
            ),
        };

    // Automatic word wrapping for the title (approx 36 characters per line at font-size 56)
    let safe_title: String = params.title.chars().take(240).collect();
    let words: Vec<&str> = safe_title.split_whitespace().collect();
    let mut lines = Vec::new();
    let mut current_line = String::new();
    for word in words {
        if current_line.len() + word.len() + 1 > 38 && !current_line.is_empty() {
            lines.push(current_line);
            current_line = word.to_string();
        } else if current_line.is_empty() {
            current_line = word.to_string();
        } else {
            current_line.push(' ');
            current_line.push_str(word);
        }
    }
    if !current_line.is_empty() {
        lines.push(current_line);
    }
    if lines.is_empty() {
        lines.push("Yav.rs Application".to_string());
    }

    let title_start_y = if lines.len() == 1 {
        300
    } else if lines.len() == 2 {
        260
    } else {
        220
    };
    let mut title_tspans = String::new();
    for (idx, line) in lines.iter().take(3).enumerate() {
        let y = title_start_y + (idx as i32 * 68);
        title_tspans.push_str(&format!(
            r#"<tspan x="96" y="{y}">{}</tspan>"#,
            yav_core::escape_html(line)
        ));
    }

    let subtitle_y = title_start_y + (lines.len().min(3) as i32 * 68) + 24;
    let subtitle_svg = if let Some(ref sub) = params.subtitle {
        let clamped_sub: String = sub.chars().take(240).collect();
        let esc_sub = yav_core::escape_html(&clamped_sub);
        format!(
            r#"<text x="96" y="{subtitle_y}" fill="{subtext_color}" font-family="system-ui, -apple-system, sans-serif" font-size="28" font-weight="400">{esc_sub}</text>"#
        )
    } else {
        String::new()
    };

    let badge_svg = if let Some(ref badge_text) = params.badge {
        let clamped_badge: String = badge_text.chars().take(48).collect();
        let badge_chars = clamped_badge.chars().count();
        let bw = (badge_chars * 10 + 28).max(80);
        let esc_badge = yav_core::escape_html(&clamped_badge);
        format!(
            r#"<g transform="translate(96, 110)">
                <rect rx="14" width="{bw}" height="38" fill="{badge_bg}" stroke="{accent_color}" stroke-opacity="0.4" stroke-width="1.5"/>
                <text x="{bx}" y="24" fill="{accent_color}" font-family="system-ui, -apple-system, sans-serif" font-size="16" font-weight="600">{esc_badge}</text>
            </g>"#,
            bx = bw / 2
        )
    } else {
        String::new()
    };

    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
  <defs>
    <linearGradient id="bg" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="{c0}"/>
      <stop offset="100%" stop-color="{c1}"/>
    </linearGradient>
    <radialGradient id="glow" cx="85%" cy="15%" r="65%">
      <stop offset="0%" stop-color="{c2}"/>
      <stop offset="100%" stop-color="rgba(0,0,0,0)"/>
    </radialGradient>
    <pattern id="grid" width="40" height="40" patternUnits="userSpaceOnUse">
      <path d="M 40 0 L 0 0 0 40" fill="none" stroke="rgba(255,255,255,0.04)" stroke-width="1"/>
    </pattern>
  </defs>

  <!-- Background -->
  <rect width="{w}" height="{h}" fill="url(#bg)"/>
  <rect width="{w}" height="{h}" fill="url(#glow)"/>
  <rect width="{w}" height="{h}" fill="url(#grid)"/>

  <!-- Brand badge -->
  {badge_svg}

  <!-- Title -->
  <text fill="{text_color}" font-family="system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif" font-size="56" font-weight="800" letter-spacing="-0.02em">
    {title_tspans}
  </text>

  <!-- Subtitle -->
  {subtitle_svg}

  <!-- Footer branding -->
  <g transform="translate(96, 560)">
    <circle cx="12" cy="-6" r="8" fill="{accent_color}"/>
    <text x="32" y="0" fill="{subtext_color}" font-family="system-ui, -apple-system, sans-serif" font-size="20" font-weight="600" letter-spacing="0.04em">YAV.RS</text>
  </g>
</svg>"#,
        w = w,
        h = h,
        c0 = bg_gradient.0,
        c1 = bg_gradient.1,
        c2 = bg_gradient.2,
    )
}

type OgPalette = ([u8; 3], [u8; 3], [u8; 3], [u8; 3], [u8; 3]);

fn theme_rgb_palette(theme: &str) -> OgPalette {
    match theme {
        "indigo" => (
            [15, 23, 42],
            [30, 27, 75],
            [129, 140, 248],
            [248, 250, 252],
            [203, 213, 225],
        ),
        "emerald" => (
            [6, 78, 59],
            [2, 44, 34],
            [52, 211, 153],
            [240, 253, 244],
            [167, 243, 208],
        ),
        "sunset" => (
            [30, 27, 75],
            [67, 20, 7],
            [251, 113, 133],
            [255, 241, 242],
            [254, 205, 211],
        ),
        "minimal" => (
            [248, 250, 252],
            [226, 232, 240],
            [224, 89, 47],
            [15, 23, 42],
            [71, 85, 105],
        ),
        _ => (
            [11, 11, 12],
            [23, 23, 24],
            [224, 89, 47],
            [236, 233, 227],
            [161, 161, 170],
        ),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Pure-Rust anti-aliased vector SDF stroke font renderer (no external crates)
// ─────────────────────────────────────────────────────────────────────────────

use crate::og_glyphs::{
    accent_segments, decompose_latin, expand_ligatures, measure_text_width, vector_glyph,
    wrap_text_measured, Seg,
};

#[inline]
fn dist_point_to_seg(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-6 {
        return ((px - x1).powi(2) + (py - y1).powi(2)).sqrt();
    }
    let t = (((px - x1) * dx + (py - y1) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = x1 + t * dx;
    let proj_y = y1 + t * dy;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}

fn blend_pixel(img: &mut image::RgbaImage, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
    if x < 0 || y < 0 || alpha <= 0.0 {
        return;
    }
    let (ux, uy) = (x as u32, y as u32);
    if ux >= img.width() || uy >= img.height() {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let p = img.get_pixel_mut(ux, uy);
    p[0] = (p[0] as f32 * (1.0 - a) + rgb[0] as f32 * a).round() as u8;
    p[1] = (p[1] as f32 * (1.0 - a) + rgb[1] as f32 * a).round() as u8;
    p[2] = (p[2] as f32 * (1.0 - a) + rgb[2] as f32 * a).round() as u8;
    p[3] = 255;
}

struct TextStyle {
    font_size: f32,
    stroke_width: f32,
    tracking: f32,
    rgb: [u8; 3],
    opacity: f32,
}

fn draw_text(img: &mut image::RgbaImage, text: &str, start_x: f32, top_y: f32, style: TextStyle) {
    let TextStyle {
        font_size,
        stroke_width,
        tracking,
        rgb,
        opacity,
    } = style;
    let expanded = expand_ligatures(text);
    let radius = (stroke_width * 0.5).max(0.6);
    let pad = radius + 1.5;
    let mut cursor_x = start_x;

    for ch in expanded.chars() {
        let (base, accent) = decompose_latin(ch);
        let (base_segs, adv) = vector_glyph(base);
        let mut all_segs: Vec<Seg> = Vec::with_capacity(base_segs.len() + 4);
        all_segs.extend_from_slice(base_segs);
        if let Some(acc) = accent {
            all_segs.extend(accent_segments(acc, adv * 0.45, base.is_ascii_uppercase()));
        }
        if !all_segs.is_empty() {
            let mut min_x = f32::MAX;
            let mut min_y = f32::MAX;
            let mut max_x = f32::MIN;
            let mut max_y = f32::MIN;
            for &(x1, y1, x2, y2) in &all_segs {
                min_x = min_x.min(x1).min(x2);
                min_y = min_y.min(y1).min(y2);
                max_x = max_x.max(x1).max(x2);
                max_y = max_y.max(y1).max(y2);
            }
            let x0 = (cursor_x + min_x * font_size - pad).floor() as i32;
            let y0 = (top_y + min_y * font_size - pad).floor() as i32;
            let x1 = (cursor_x + max_x * font_size + pad).ceil() as i32;
            let y1 = (top_y + max_y * font_size + pad).ceil() as i32;

            for py in y0..=y1 {
                if py < 0 || py as u32 >= img.height() {
                    continue;
                }
                let pyf = py as f32 + 0.5;
                for px in x0..=x1 {
                    if px < 0 || px as u32 >= img.width() {
                        continue;
                    }
                    let pxf = px as f32 + 0.5;
                    let mut min_d = f32::MAX;
                    for &(sx1, sy1, sx2, sy2) in &all_segs {
                        let d = dist_point_to_seg(
                            pxf,
                            pyf,
                            cursor_x + sx1 * font_size,
                            top_y + sy1 * font_size,
                            cursor_x + sx2 * font_size,
                            top_y + sy2 * font_size,
                        );
                        if d < min_d {
                            min_d = d;
                        }
                    }
                    let cov = (radius + 0.65 - min_d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        blend_pixel(img, px, py, rgb, cov * opacity);
                    }
                }
            }
        }
        cursor_x += adv * font_size + tracking;
    }
}

struct RoundedRectSpec {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    corner: f32,
    fill: [u8; 3],
    fill_alpha: f32,
    border: [u8; 3],
    border_alpha: f32,
}

fn draw_rounded_rect(img: &mut image::RgbaImage, spec: RoundedRectSpec) {
    let RoundedRectSpec {
        x: rx,
        y: ry,
        w: rw,
        h: rh,
        corner,
        fill,
        fill_alpha,
        border,
        border_alpha,
    } = spec;
    let x0 = (rx - 2.0).floor() as i32;
    let y0 = (ry - 2.0).floor() as i32;
    let x1 = (rx + rw + 2.0).ceil() as i32;
    let y1 = (ry + rh + 2.0).ceil() as i32;
    let corner = corner.min(rw * 0.5).min(rh * 0.5).max(0.0);
    let cx = rx + rw * 0.5;
    let cy = ry + rh * 0.5;
    let hw = rw * 0.5 - corner;
    let hh = rh * 0.5 - corner;

    for py in y0..=y1 {
        let dy = (py as f32 + 0.5 - cy).abs() - hh;
        for px in x0..=x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - hw;
            let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            let inside = dx.max(dy).min(0.0);
            let sdf = outside + inside - corner;
            if sdf <= 0.5 {
                let cov = (0.5 - sdf).clamp(0.0, 1.0);
                blend_pixel(img, px, py, fill, cov * fill_alpha);
            }
            let edge_d = (sdf + 0.75).abs();
            if edge_d <= 1.25 {
                let bcov = (1.25 - edge_d).clamp(0.0, 1.0);
                blend_pixel(img, px, py, border, bcov * border_alpha);
            }
        }
    }
}

fn draw_circle(img: &mut image::RgbaImage, cx: f32, cy: f32, r: f32, rgb: [u8; 3]) {
    let x0 = (cx - r - 1.5).floor() as i32;
    let y0 = (cy - r - 1.5).floor() as i32;
    let x1 = (cx + r + 1.5).ceil() as i32;
    let y1 = (cy + r + 1.5).ceil() as i32;
    for py in y0..=y1 {
        for px in x0..=x1 {
            let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
            let cov = (r + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(img, px, py, rgb, cov);
            }
        }
    }
}

/// Render a 1200x630 PNG social card purely in Rust with real anti-aliased vector
/// glyph rasterization (ASCII + Latin-1 accents, word-wrapped title/subtitle, badge pill,
/// themed gradient, blueprint grid, corner glow, and `YAV.RS` footer branding).
#[must_use]
pub fn generate_og_png(params: &OgImageParams) -> Vec<u8> {
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    let w = params.width.clamp(600, 2400);
    let h = params.height.clamp(315, 1260);
    let (c0, c1, accent, fg, sub_fg) = theme_rgb_palette(&params.theme);

    let mut img = RgbaImage::new(w, h);
    let wf = w as f32;
    let hf = h as f32;
    let scale = wf / 1200.0;

    for y in 0..h {
        let ty = y as f32 / hf;
        for x in 0..w {
            let tx = x as f32 / wf;
            let blend = (tx * 0.6 + ty * 0.4).clamp(0.0, 1.0);
            let mut r = c0[0] as f32 * (1.0 - blend) + c1[0] as f32 * blend;
            let mut g = c0[1] as f32 * (1.0 - blend) + c1[1] as f32 * blend;
            let mut b = c0[2] as f32 * (1.0 - blend) + c1[2] as f32 * blend;

            // Subtle architectural blueprint grid every 48px
            if x % 48 == 0 || y % 48 == 0 {
                r = (r + 8.0).min(255.0);
                g = (g + 8.0).min(255.0);
                b = (b + 8.0).min(255.0);
            }

            // Editorial corner accent glow
            let dx = tx - 0.85;
            let dy = ty - 0.18;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq < 0.32 {
                let glow = (1.0 - dist_sq / 0.32).powi(2) * 0.24;
                r = r * (1.0 - glow) + accent[0] as f32 * glow;
                g = g * (1.0 - glow) + accent[1] as f32 * glow;
                b = b * (1.0 - glow) + accent[2] as f32 * glow;
            }

            img.put_pixel(x, y, Rgba([r as u8, g as u8, b as u8, 255]));
        }
    }

    // Left accent rule
    let bar_x0 = (56.0 * scale).round() as u32;
    let bar_x1 = (64.0 * scale).round().max(bar_x0 as f32 + 2.0) as u32;
    let bar_y0 = (48.0 * scale).round() as u32;
    let bar_y1 = h.saturating_sub(bar_y0);
    for y in bar_y0..bar_y1 {
        for x in bar_x0..bar_x1.min(w) {
            img.put_pixel(x, y, Rgba([accent[0], accent[1], accent[2], 255]));
        }
    }

    let left_x = 96.0 * scale;
    let max_text_w = wf - left_x - 84.0 * scale;

    // Badge pill with rasterized label
    if let Some(ref badge_raw) = params.badge {
        let badge_text: String = badge_raw.chars().take(48).collect();
        if !badge_text.trim().is_empty() {
            let b_font = 17.0 * scale;
            let b_track = 1.1 * scale;
            let tw = measure_text_width(&badge_text, b_font, b_track);
            let pill_w = (tw + 36.0 * scale).min(max_text_w);
            let pill_h = 38.0 * scale;
            let pill_y = 96.0 * scale;
            draw_rounded_rect(
                &mut img,
                RoundedRectSpec {
                    x: left_x,
                    y: pill_y,
                    w: pill_w,
                    h: pill_h,
                    corner: pill_h * 0.5,
                    fill: accent,
                    fill_alpha: 0.18,
                    border: accent,
                    border_alpha: 0.45,
                },
            );
            draw_text(
                &mut img,
                &badge_text,
                left_x + 18.0 * scale,
                pill_y + (pill_h - b_font) * 0.5,
                TextStyle {
                    font_size: b_font,
                    stroke_width: 2.2 * scale,
                    tracking: b_track,
                    rgb: accent,
                    opacity: 1.0,
                },
            );
        }
    }

    // Real anti-aliased word-wrapped title glyphs
    let clamped_title: String = params.title.chars().take(240).collect();
    let title_src = if clamped_title.trim().is_empty() {
        "Yav.rs Application".to_string()
    } else {
        clamped_title
    };
    let t_font = 52.0 * scale;
    let t_track = 2.0 * scale;
    let t_line_h = 70.0 * scale;
    let t_lines = wrap_text_measured(&title_src, t_font, t_track, max_text_w, 3);
    let t_start_y = match t_lines.len() {
        1 => 255.0 * scale,
        2 => 222.0 * scale,
        _ => 188.0 * scale,
    };
    for (idx, line) in t_lines.iter().enumerate() {
        let ly = t_start_y + idx as f32 * t_line_h;
        // Subtle drop shadow for depth & readability on dark/gradient cards
        draw_text(
            &mut img,
            line,
            left_x + 1.5 * scale,
            ly + 2.0 * scale,
            TextStyle {
                font_size: t_font,
                stroke_width: 5.8 * scale,
                tracking: t_track,
                rgb: [0, 0, 0],
                opacity: 0.28,
            },
        );
        draw_text(
            &mut img,
            line,
            left_x,
            ly,
            TextStyle {
                font_size: t_font,
                stroke_width: 5.8 * scale,
                tracking: t_track,
                rgb: fg,
                opacity: 1.0,
            },
        );
    }

    // Optional subtitle glyphs
    if let Some(ref sub_raw) = params.subtitle {
        let clamped_sub: String = sub_raw.chars().take(240).collect();
        if !clamped_sub.trim().is_empty() {
            let s_font = 25.0 * scale;
            let s_track = 1.0 * scale;
            let s_lines = wrap_text_measured(&clamped_sub, s_font, s_track, max_text_w, 2);
            let s_start_y = t_start_y + t_lines.len() as f32 * t_line_h + 26.0 * scale;
            for (idx, line) in s_lines.iter().enumerate() {
                draw_text(
                    &mut img,
                    line,
                    left_x,
                    s_start_y + idx as f32 * 36.0 * scale,
                    TextStyle {
                        font_size: s_font,
                        stroke_width: 2.6 * scale,
                        tracking: s_track,
                        rgb: sub_fg,
                        opacity: 0.95,
                    },
                );
            }
        }
    }

    // Footer branding dot + "YAV.RS"
    let foot_y = hf - 64.0 * scale;
    draw_circle(
        &mut img,
        left_x + 8.0 * scale,
        foot_y + 9.0 * scale,
        8.0 * scale,
        accent,
    );
    draw_text(
        &mut img,
        "YAV.RS",
        left_x + 28.0 * scale,
        foot_y,
        TextStyle {
            font_size: 19.0 * scale,
            stroke_width: 2.5 * scale,
            tracking: 2.2 * scale,
            rgb: sub_fg,
            opacity: 0.95,
        },
    );

    let mut out = Cursor::new(Vec::new());
    if img.write_to(&mut out, ImageFormat::Png).is_ok() {
        out.into_inner()
    } else {
        Vec::new()
    }
}

/// Axum route handler for `/_yav/og`.
pub async fn og_image_handler(Query(params): Query<OgImageParams>) -> Response {
    let is_png = params.format.eq_ignore_ascii_case("png");
    let (content_type, body_bytes): (&'static str, Vec<u8>) = if is_png {
        let png = tokio::task::spawn_blocking(move || generate_og_png(&params))
            .await
            .unwrap_or_default();
        if png.is_empty() {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to render OG PNG image",
            )
                .into_response();
        }
        ("image/png", png)
    } else {
        (
            "image/svg+xml; charset=utf-8",
            generate_og_svg(&params).into_bytes(),
        )
    };

    let mut hasher = Sha256::new();
    hasher.update(&body_bytes);
    let digest = hasher.finalize();
    let etag = format!(
        "\"{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}\"",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    );

    let mut resp = (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        body_bytes,
    )
        .into_response();

    if let Ok(etag_val) = HeaderValue::from_str(&etag) {
        resp.headers_mut().insert(header::ETAG, etag_val);
    }
    resp
}

/// Rasterize an arbitrary SVG document into PNG bytes via `resvg` (`feature = "svg-raster"`).
///
/// Loads system fonts lazily when present so SVG `<text>` elements render accurately.
#[cfg(feature = "svg-raster")]
pub fn render_svg_to_png(svg: &str, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let w = width.clamp(1, 4096);
    let h = height.clamp(1, 4096);
    let opts = resvg::usvg::Options::default();
    let font_resolver = resvg::usvg::FontdbResolver::new(|| {
        let mut fontdb = resvg::usvg::fontdb::Database::new();
        fontdb.load_system_fonts();
        fontdb
    });
    let resolvers = resvg::usvg::Resolvers {
        font: &font_resolver,
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &opts, &resolvers)
        .map_err(|e| format!("Failed parsing SVG with resvg: {e}"))?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| "Failed allocating tiny-skia pixmap".to_string())?;
    let size = tree.size();
    let sx = w as f32 / size.width().max(1.0);
    let sy = h as f32 / size.height().max(1.0);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    pixmap
        .encode_png()
        .map_err(|e| format!("Failed encoding PNG with tiny-skia: {e}"))
}

/// Draw anti-aliased UTF-8 text onto an RGBA pixel buffer using caller-supplied
/// TrueType/OpenType font bytes via `ab_glyph` (`feature = "ttf-fonts"`).
#[cfg(feature = "ttf-fonts")]
#[allow(clippy::too_many_arguments)]
pub fn draw_text_ttf(
    rgba: &mut [u8],
    img_w: u32,
    img_h: u32,
    font_bytes: &[u8],
    text: &str,
    start_x: f32,
    baseline_y: f32,
    px_scale: f32,
    color: [u8; 3],
) -> Result<(), String> {
    use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};

    if rgba.len() < (img_w as usize) * (img_h as usize) * 4 {
        return Err("RGBA buffer too small for declared image dimensions".to_string());
    }
    let font =
        FontRef::try_from_slice(font_bytes).map_err(|e| format!("Invalid TTF/OTF font: {e}"))?;
    let scale = PxScale::from(px_scale.max(4.0));
    let scaled = font.as_scaled(scale);
    let mut caret_x = start_x;
    let mut prev = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(prev_gid) = prev {
            caret_x += scaled.kern(prev_gid, gid);
        }
        let glyph = gid.with_scale_and_position(scale, point(caret_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as u32) < img_w && (py as u32) < img_h {
                    let idx = ((py as u32) * img_w + (px as u32)) as usize * 4;
                    let a = cov.clamp(0.0, 1.0);
                    let inv = 1.0 - a;
                    rgba[idx] = (f32::from(color[0]) * a + f32::from(rgba[idx]) * inv) as u8;
                    rgba[idx + 1] =
                        (f32::from(color[1]) * a + f32::from(rgba[idx + 1]) * inv) as u8;
                    rgba[idx + 2] =
                        (f32::from(color[2]) * a + f32::from(rgba[idx + 2]) * inv) as u8;
                    rgba[idx + 3] = 255;
                }
            });
        }
        caret_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_og_svg_and_png_rendering() {
        let params = OgImageParams {
            title: "Supercharging Full-Stack Rust with Yav.rs".to_string(),
            subtitle: Some("Zero JS build tools, 100% native performance".to_string()),
            badge: Some("Documentation".to_string()),
            theme: "indigo".to_string(),
            format: "svg".to_string(),
            width: 1200,
            height: 630,
        };

        let svg = generate_og_svg(&params);
        assert!(svg.contains("<svg"));
        assert!(svg.contains("Supercharging Full-Stack Rust"));
        assert!(svg.contains("Documentation"));
        assert!(svg.contains("YAV.RS"));
        assert!(svg.contains("width=\"1200\""));
        assert!(svg.contains("height=\"630\""));

        let png = generate_og_png(&params);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 500);

        let mut alt_params = params.clone();
        alt_params.title = "Different Glyph Title Éé€".to_string();
        let alt_png = generate_og_png(&alt_params);
        assert_ne!(png, alt_png);
    }

    #[test]
    fn test_og_image_url_encoding() {
        let url = og_image_url(
            "Fast & Furious: Rust",
            Some("Next.js Parity"),
            Some("Release"),
        );
        assert!(url.starts_with("/_yav/og?title="));
        assert!(url.contains("Fast"));
        assert!(url.contains("subtitle="));
        assert!(url.contains("badge="));
        assert!(og_image_png_url("Fast", None, None).ends_with("&format=png"));
    }

    #[cfg(feature = "svg-raster")]
    #[test]
    fn test_resvg_rasterizes_og_svg_to_png() {
        let params = OgImageParams {
            title: "Resvg OG".into(),
            subtitle: Some("Vector to PNG".into()),
            badge: Some("v0.3.1".into()),
            theme: "dark".into(),
            format: "svg".into(),
            width: 600,
            height: 315,
        };
        let svg = generate_og_svg(&params);
        let png = render_svg_to_png(&svg, 600, 315).expect("resvg rasterization should succeed");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 500);
    }
}
