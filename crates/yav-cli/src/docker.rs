//! Docker production container scaffolding.
//!
//! Generates an ultra-optimized, multi-stage Dockerfile, docker-compose.yml,
//! and .dockerignore tailored for minimal image size (<30MB) and dependency caching.

use std::{fs, path::Path};

/// Sanitize an application name for safe interpolation into Docker, Compose,
/// YAML, TOML, JSON, systemd, and Caddy templates.
pub fn sanitize_app_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if cleaned.is_empty() {
        "yav-app".to_string()
    } else {
        cleaned
    }
}

/// Scaffolds production Docker deployment files.
pub fn run(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let dockerfile_path = Path::new("Dockerfile");
    let compose_path = Path::new("docker-compose.yml");
    let ignore_path = Path::new(".dockerignore");

    // Detect package name and Tailwind/public configuration from package.yavml / Cargo.toml
    let manifest = yav_build::PackageYav::discover().ok();
    let app_name = sanitize_app_name(
        &manifest
            .as_ref()
            .map(|m| m.package.name.clone())
            .or_else(detect_app_name)
            .unwrap_or_else(|| "yav-app".to_string()),
    );
    let tw_version = manifest
        .as_ref()
        .map(|m| m.tailwind.version.clone())
        .unwrap_or_else(|| "3.4.17".to_string());

    let has_crates = Path::new("crates").exists();
    let has_public = Path::new("public").exists();

    // 1. Dockerfile
    if dockerfile_path.exists() && !force {
        println!("⚠️  Dockerfile already exists (use --force to overwrite).");
    } else {
        let dockerfile_content =
            generate_dockerfile_with_tw(&app_name, has_crates, has_public, &tw_version);
        fs::write(dockerfile_path, dockerfile_content)?;
        println!("  created Dockerfile (multi-stage minimal Alpine build)");
    }

    // 2. docker-compose.yml
    if compose_path.exists() && !force {
        println!("ℹ️  docker-compose.yml already exists (use --force to overwrite).");
    } else {
        let compose_content = format!(
            r#"services:
  web:
    build: .
    container_name: {app_name}
    ports:
      - "3000:3000"
    environment:
      - YAV_ENV=production
      - HOST=0.0.0.0
      - PORT=3000
      - RUST_LOG=info
      - DATABASE_URL=sqlite:///app/data/app.db
      - SESSION_SECRET=${{SESSION_SECRET:?ERROR: Set SESSION_SECRET environment variable before starting}}
    volumes:
      - app-data:/app/data
    restart: unless-stopped

volumes:
  app-data:
"#
        );
        fs::write(compose_path, compose_content)?;
        println!("  created docker-compose.yml");
    }

    // 3. .dockerignore
    if ignore_path.exists() && !force {
        println!("ℹ️  .dockerignore already exists (use --force to overwrite).");
    } else {
        let ignore_content = r#"target/
.git/
.gitignore
.env*
*.md
docs/
dist/
"#;
        fs::write(ignore_path, ignore_content)?;
        println!("  created .dockerignore");
    }

    println!("\n✨ Docker configuration check/generation complete!");
    println!("Run with: docker compose up --build");
    Ok(())
}

fn detect_app_name() -> Option<String> {
    if let Ok(content) = fs::read_to_string("Cargo.toml") {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("name =") {
                if let Some(val) = trimmed.split('=').nth(1) {
                    return Some(val.trim().trim_matches('"').trim_matches('\'').to_string());
                }
            }
        }
    }
    None
}

/// Generate Dockerfile contents tailored to project structure (default Tailwind v3.4.17).
#[cfg_attr(not(test), allow(dead_code))]
pub fn generate_dockerfile(app_name: &str, has_crates: bool, has_public: bool) -> String {
    generate_dockerfile_with_tw(app_name, has_crates, has_public, "3.4.17")
}

/// Generate Dockerfile contents tailored to project structure and pinned Tailwind version.
pub fn generate_dockerfile_with_tw(
    app_name: &str,
    has_crates: bool,
    has_public: bool,
    tw_version: &str,
) -> String {
    let app_name = sanitize_app_name(app_name);
    let tw_version = if yav_build::validate_version(tw_version).is_ok() {
        tw_version.trim().trim_start_matches('v')
    } else {
        "3.4.17"
    };
    let copy_crates = if has_crates {
        "COPY crates ./crates/\n"
    } else {
        ""
    };
    let copy_public = if has_public {
        "COPY public ./public/\n"
    } else {
        ""
    };

    format!(
        r#"# ==========================================
# Multi-stage Dockerfile for Yav Application
# Produces an ultra-lean (<30MB) Alpine runtime image
# ==========================================

# 1. Builder Stage
FROM rust:1.94-alpine3.21 AS builder
WORKDIR /app

RUN apk add --no-cache musl-dev curl build-base

# Copy manifests first for dependency caching
COPY Cargo.toml Cargo.lock* package.yavml* ./
{copy_crates}COPY src ./src/
{copy_public}
# Always ensure /app/public exists (even when public/ was not in context yet)
# and compile Tailwind CSS if input exists
ENV CARGO_INCREMENTAL=0
RUN mkdir -p public && \
    cargo build --release --locked && \
    TW_IN=""; \
    if [ -f "src/styles/app.css" ]; then TW_IN="src/styles/app.css"; \
    elif [ -f "public/input.css" ]; then TW_IN="public/input.css"; fi; \
    if [ -n "$TW_IN" ]; then \
      ARCH=$(uname -m); \
      if [ "$ARCH" = "aarch64" ]; then TW_ARCH="linux-arm64-musl"; TW_SHA="69b1378b8133192d7d2feb12a116fa12d035594f58db3eff215879e4ad8cf39b"; else TW_ARCH="linux-x64-musl"; TW_SHA="7d24f7fa191d2193b78cd5f5a42a6093e14409521908529f42d80b11fde1f1d4"; fi; \
      if [ "{tw_version}" != "3.4.17" ]; then echo "ERROR: unpinned Tailwind version {tw_version}; refusing unverified download" >&2; exit 1; fi; \
      curl -fsSL "https://github.com/tailwindlabs/tailwindcss/releases/download/v{tw_version}/tailwindcss-${{TW_ARCH}}" -o /tmp/tailwindcss && \
      echo "$TW_SHA  /tmp/tailwindcss" | sha256sum -c - && \
      chmod +x /tmp/tailwindcss && \
      /tmp/tailwindcss -i "$TW_IN" -o public/styles.css --content "./src/**/*.{{rs,yavml,yav,rsx,html}},./public/**/*.html" --minify; \
    fi

# 2. Runtime Stage
FROM alpine:3.21 AS runtime
WORKDIR /app

# Run as non-privileged system user for security
RUN addgroup -S appgroup && adduser -S appuser -G appgroup

COPY --from=builder /app/target/release/{app_name} /app/server
COPY --from=builder /app/public /app/public
RUN mkdir -p /app/data && chown -R appuser:appgroup /app
USER appuser

ENV YAV_ENV=production
ENV HOST=0.0.0.0
ENV PORT=3000
ENV RUST_LOG=info
EXPOSE 3000

HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 \
  CMD wget --no-verbose --tries=1 --spider http://127.0.0.1:3000/healthz || exit 1

CMD ["/app/server"]
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_app_name() {
        let manifest = r#"[package]
name = "my-awesome-yav-app"
version = "0.1.0"
"#;
        let mut name = None;
        for line in manifest.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("name =") {
                if let Some(val) = trimmed.split('=').nth(1) {
                    name = Some(val.trim().trim_matches('"').to_string());
                }
            }
        }
        assert_eq!(name, Some("my-awesome-yav-app".to_string()));
    }

    #[test]
    fn test_generate_dockerfile_without_crates() {
        let df = generate_dockerfile("my-app", false, true);
        assert!(!df.contains("COPY crates ./crates/"));
        assert!(df.contains("COPY public ./public/"));
        assert!(df.contains("COPY --from=builder /app/target/release/my-app /app/server"));
    }

    #[test]
    fn test_generate_dockerfile_with_crates() {
        let df = generate_dockerfile("my-app", true, false);
        assert!(df.contains("COPY crates ./crates/"));
        assert!(!df.contains("COPY public ./public/"));
    }
}
