//! Cloud and server deployment scaffolding (`yav deploy`).
//!
//! Provides ready-to-run deployment templates for Fly.io, Shuttle.rs, Railway,
//! Systemd VPS, Render.com, Cloudflare Containers, Caddy, and Docker multi-stage.

use clap::Subcommand;
use std::fs;
use std::path::Path;

#[derive(Subcommand, Debug, Clone)]
pub enum DeployTarget {
    /// Scaffold Fly.io configuration (fly.toml)
    Fly {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold Shuttle.rs configuration (Shuttle.toml)
    Shuttle {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold Railway deployment configuration (railway.json)
    Railway {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold Linux systemd service unit file
    Systemd {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold Render.com Blueprint configuration (render.yaml)
    Render {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold Cloudflare Containers / Workers configuration (wrangler.toml)
    Cloudflare {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold Caddy reverse proxy configuration (Caddyfile)
    Caddy {
        #[arg(short, long)]
        force: bool,
    },
    /// Generate an optimized Docker multi-stage Dockerfile
    Docker {
        #[arg(short, long)]
        force: bool,
    },
    /// Generate a docker-compose.yml for local development with services
    Compose {
        #[arg(short, long)]
        force: bool,
    },
    /// Export serverless adapter config (AWS Lambda SAM template or Cloudflare Worker)
    Serverless {
        /// Target provider (`lambda` or `cloudflare`)
        #[arg(short, long, default_value = "lambda")]
        provider: String,
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold Tauri v2 desktop wrapper (`src-tauri/`)
    Tauri {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold embedded Mobile WebView + native capability bridge (`mobile/`)
    Mobile {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold a terminal UI (Ratatui) runner reusing yav-core components
    Tui {
        #[arg(short, long)]
        force: bool,
    },
}

pub fn run(target: &DeployTarget) -> Result<(), Box<dyn std::error::Error>> {
    match target {
        DeployTarget::Fly { force } => scaffold_fly(*force),
        DeployTarget::Shuttle { force } => scaffold_shuttle(*force),
        DeployTarget::Railway { force } => scaffold_railway(*force),
        DeployTarget::Systemd { force } => scaffold_systemd(*force),
        DeployTarget::Render { force } => scaffold_render(*force),
        DeployTarget::Cloudflare { force } => scaffold_cloudflare(*force),
        DeployTarget::Caddy { force } => scaffold_caddy(*force),
        DeployTarget::Docker { force } => scaffold_docker(*force),
        DeployTarget::Compose { force } => scaffold_compose(*force),
        DeployTarget::Serverless { provider, force } => scaffold_serverless(provider, *force),
        DeployTarget::Tauri { force } => scaffold_tauri(*force),
        DeployTarget::Mobile { force } => scaffold_mobile(*force),
        DeployTarget::Tui { force } => scaffold_tui(*force),
    }
}

fn detect_app_name() -> String {
    if let Ok(content) = fs::read_to_string("package.yavml") {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("name =") {
                if let Some(val) = trimmed.split('=').nth(1) {
                    return val.trim().trim_matches('"').trim_matches('\'').to_string();
                }
            }
        }
    }
    if let Ok(content) = fs::read_to_string("Cargo.toml") {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("name =") {
                if let Some(val) = trimmed.split('=').nth(1) {
                    return val.trim().trim_matches('"').trim_matches('\'').to_string();
                }
            }
        }
    }
    "yav-app".to_string()
}

fn scaffold_fly(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let fly_path = Path::new("fly.toml");
    if fly_path.exists() && !force {
        println!("\x1b[33m⚠️ fly.toml already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }

    let app_name = detect_app_name();
    let content = format!(
        r#"app = "{app_name}"
primary_region = "cdg"

[build]
  dockerfile = "Dockerfile"

[env]
  YAV_ENV = "production"

[http_service]
  internal_port = 3000
  force_https = true
  auto_stop_machines = 'stop'
  auto_start_machines = true
  min_machines_running = 1
  processes = ['app']

[[http_service.checks]]
  interval = '15s'
  timeout = '2s'
  grace_period = '5s'
  method = 'get'
  path = '/healthz'

[[vm]]
  memory = '512mb'
  cpu_kind = 'shared'
  cpus = 1
"#
    );

    fs::write(fly_path, content)?;
    println!("\x1b[32m✔ Created fly.toml for Fly.io deployment\x1b[0m");
    println!("  Run: fly launch && fly deploy");
    Ok(())
}

fn scaffold_shuttle(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let shuttle_path = Path::new("Shuttle.toml");
    if shuttle_path.exists() && !force {
        println!("\x1b[33m⚠️ Shuttle.toml already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }

    let app_name = detect_app_name();
    let content = format!(
        r#"name = "{app_name}"
"#
    );

    fs::write(shuttle_path, content)?;
    println!("\x1b[32m✔ Created Shuttle.toml for Shuttle.rs deployment\x1b[0m");
    println!("  Run: cargo shuttle deploy");
    Ok(())
}

fn scaffold_railway(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let railway_path = Path::new("railway.json");
    if railway_path.exists() && !force {
        println!("\x1b[33m⚠️ railway.json already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }

    let content = r#"{
  "$schema": "https://railway.app/railway.schema.json",
  "build": {
    "builder": "DOCKERFILE",
    "dockerfilePath": "Dockerfile"
  },
  "deploy": {
    "numReplicas": 1,
    "restartPolicyType": "ON_FAILURE",
    "restartPolicyMaxRetries": 10
  }
}
"#;

    fs::write(railway_path, content)?;
    println!("\x1b[32m✔ Created railway.json for Railway.app deployment\x1b[0m");
    println!("  Run: railway up");
    Ok(())
}

fn scaffold_systemd(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let app_name = detect_app_name();
    let service_filename = format!("{app_name}.service");
    let service_path = Path::new(&service_filename);
    if service_path.exists() && !force {
        println!("\x1b[33m⚠️ {service_filename} already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }

    let content = format!(
        r#"[Unit]
Description={app_name} web service (Yav.rs)
After=network.target

[Service]
Type=simple
User=www-data
Group=www-data
WorkingDirectory=/var/www/{app_name}
ExecStart=/var/www/{app_name}/{app_name}
Restart=always
RestartSec=5s
Environment=YAV_ENV=production
Environment=PORT=3000
Environment=RUST_LOG=info
# Store SESSION_SECRET in /etc/{app_name}.env (chmod 600 root:www-data) — systemd does not expand bash `${{VAR:?}}` syntax.
EnvironmentFile=-/etc/{app_name}.env

# Hardening
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=full
ProtectHome=true

[Install]
WantedBy=multi-user.target
"#
    );

    fs::write(service_path, content)?;
    println!("\x1b[32m✔ Created {service_filename} systemd service unit file\x1b[0m");
    println!("  Install on Linux: sudo cp {service_filename} /etc/systemd/system/ && sudo systemctl enable --now {app_name}");
    Ok(())
}

pub fn generate_render_yaml(app_name: &str) -> String {
    format!(
        r#"services:
  - type: web
    name: {app_name}
    runtime: docker
    dockerfilePath: ./Dockerfile
    healthCheckPath: /healthz
    envVars:
      - key: YAV_ENV
        value: production
      - key: PORT
        value: "3000"
      - key: SESSION_SECRET
        generateValue: true
"#
    )
}

fn scaffold_render(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let render_path = Path::new("render.yaml");
    if render_path.exists() && !force {
        println!("\x1b[33m⚠️ render.yaml already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    let app_name = detect_app_name();
    fs::write(render_path, generate_render_yaml(&app_name))?;
    println!("\x1b[32m✔ Created render.yaml for Render.com deployment\x1b[0m");
    Ok(())
}

pub fn generate_wrangler_toml(app_name: &str) -> String {
    format!(
        r#"name = "{app_name}"
compatibility_date = "2026-01-01"

[vars]
YAV_ENV = "production"

[[containers]]
max_instances = 3
name = "{app_name}-container"
image = "./Dockerfile"
"#
    )
}

fn scaffold_cloudflare(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let wrangler_path = Path::new("wrangler.toml");
    if wrangler_path.exists() && !force {
        println!("\x1b[33m⚠️ wrangler.toml already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    let app_name = detect_app_name();
    fs::write(wrangler_path, generate_wrangler_toml(&app_name))?;
    println!("\x1b[32m✔ Created wrangler.toml for Cloudflare Containers deployment\x1b[0m");
    Ok(())
}

pub fn generate_caddyfile(app_name: &str) -> String {
    format!(
        r#"# Caddyfile for {app_name} (Auto-HTTPS & HTTP/3)
{app_name}.example.com {{
    encode zstd gzip
    handle_path /public/* {{
        root * ./public
        header Cache-Control "public, max-age=31536000, immutable"
        file_server
    }}
    reverse_proxy 127.0.0.1:3000 {{
        health_uri /healthz
        health_interval 15s
    }}
}}
"#
    )
}

fn scaffold_caddy(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let caddy_path = Path::new("Caddyfile");
    if caddy_path.exists() && !force {
        println!("\x1b[33m⚠️ Caddyfile already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    let app_name = detect_app_name();
    fs::write(caddy_path, generate_caddyfile(&app_name))?;
    println!("\x1b[32m✔ Created Caddyfile for Caddy reverse proxy deployment\x1b[0m");
    Ok(())
}

/// Generate an optimized Docker multi-stage Dockerfile for Yav applications.
pub fn generate_dockerfile(app_name: &str) -> String {
    let manifest = yav_build::PackageYav::discover().ok();
    let tw_version = manifest
        .as_ref()
        .map(|m| m.tailwind.version.as_str())
        .unwrap_or("3.4.17");
    format!(
        r#"# ─── Stage 1: Build ───────────────────────────────────────────────────
FROM rust:1.94-slim-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev curl ca-certificates && rm -rf /var/lib/apt/lists/*

WORKDIR /build

# Cache dependencies — copy manifests first
COPY Cargo.toml Cargo.lock* package.yavml* ./
RUN mkdir -p src && echo 'fn main() {{}}' > src/main.rs
RUN cargo build --release 2>/dev/null || true
RUN rm -rf src

# Copy real source, build binary, and compile Tailwind CSS if present
COPY . .
RUN mkdir -p /build/public && \
    touch src/main.rs && cargo build --release --locked && \
    TW_IN=""; \
    if [ -f "src/styles/app.css" ]; then TW_IN="src/styles/app.css"; \
    elif [ -f "public/input.css" ]; then TW_IN="public/input.css"; fi; \
    if [ -n "$TW_IN" ]; then \
      ARCH=$(uname -m); \
      if [ "$ARCH" = "aarch64" ]; then TW_ARCH="linux-arm64"; else TW_ARCH="linux-x64"; fi; \
      curl -sSL "https://github.com/tailwindlabs/tailwindcss/releases/download/v{tw_version}/tailwindcss-${{TW_ARCH}}" -o /tmp/tailwindcss && \
      chmod +x /tmp/tailwindcss && \
      /tmp/tailwindcss -i "$TW_IN" -o public/styles.css --content "./src/**/*.{{rs,yavml,yav,rsx,html}},./public/**/*.html" --minify; \
    fi

# ─── Stage 2: Runtime ────────────────────────────────────────────────
FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl && rm -rf /var/lib/apt/lists/*

RUN groupadd --gid 1001 yav && \
    useradd --uid 1001 --gid yav --shell /bin/false yav

WORKDIR /app

COPY --from=builder /build/target/release/{app_name} /app/{app_name}
COPY --from=builder /build/public /app/public

RUN mkdir -p /app/data && chown -R yav:yav /app

USER yav

ENV YAV_ENV=production
ENV HOST=0.0.0.0
ENV PORT=3000
ENV RUST_LOG=info

EXPOSE 3000

HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -fsS http://127.0.0.1:3000/healthz || exit 1

ENTRYPOINT ["/app/{app_name}"]
"#
    )
}

fn scaffold_docker(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let docker_path = Path::new("Dockerfile");
    if docker_path.exists() && !force {
        println!("\x1b[33m⚠️ Dockerfile already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    let app_name = detect_app_name();
    fs::write(docker_path, generate_dockerfile(&app_name))?;

    // Also generate .dockerignore if missing
    let ignore_path = Path::new(".dockerignore");
    if !ignore_path.exists() || force {
        fs::write(
            ignore_path,
            "target/\n.git/\n.env\nnode_modules/\n*.md\n!README.md\n.vscode/\n.idea/\n",
        )?;
        println!("\x1b[32m✔ Created .dockerignore\x1b[0m");
    }

    println!("\x1b[32m✔ Created Dockerfile (multi-stage, cached deps, non-root user)\x1b[0m");
    println!("  Build:  docker build -t {app_name} .");
    println!("  Run:    docker run -p 3000:3000 --env SESSION_SECRET=changeme {app_name}");
    Ok(())
}

/// Generate a docker-compose.yml for local development with optional services.
pub fn generate_compose_yml(app_name: &str) -> String {
    format!(
        r#"services:
  {app_name}:
    build: .
    ports:
      - "3000:3000"
    environment:
      - YAV_ENV=production
      - HOST=0.0.0.0
      - PORT=3000
      - SESSION_SECRET=${{SESSION_SECRET:?ERROR: Set SESSION_SECRET environment variable before starting}}
      - DATABASE_URL=sqlite:///app/data/app.db
    volumes:
      - app-data:/app/data
    restart: unless-stopped
    healthcheck:
      test: ["CMD", "curl", "-fsS", "http://127.0.0.1:3000/healthz"]
      interval: 15s
      timeout: 3s
      retries: 3

volumes:
  app-data:
"#
    )
}

fn scaffold_compose(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let compose_path = Path::new("docker-compose.yml");
    if compose_path.exists() && !force {
        println!("\x1b[33m⚠️ docker-compose.yml already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    let app_name = detect_app_name();
    fs::write(compose_path, generate_compose_yml(&app_name))?;
    println!("\x1b[32m✔ Created docker-compose.yml\x1b[0m");
    println!("  Run: docker compose up --build");
    Ok(())
}

fn generate_sam_template(app_name: &str) -> String {
    format!(
        r#"AWSTemplateFormatVersion: '2010-09-09'
Transform: AWS::Serverless-2016-10-31
Description: Yav.rs Serverless Deployment for {app_name}

Resources:
  YavFunction:
    Type: AWS::Serverless::Function
    Properties:
      FunctionName: {app_name}
      CodeUri: target/lambda/{app_name}/
      Handler: bootstrap
      Runtime: provided.al2023
      Architectures: [arm64]
      MemorySize: 256
      Timeout: 15
      Events:
        HttpApiEvent:
          Type: HttpApi
"#
    )
}

fn scaffold_serverless(provider: &str, force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let app_name = detect_app_name();
    if provider.eq_ignore_ascii_case("cloudflare") || provider.eq_ignore_ascii_case("cf") {
        return scaffold_cloudflare(force);
    }
    let sam_path = Path::new("template.yaml");
    if sam_path.exists() && !force {
        println!("\x1b[33m⚠️ template.yaml already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    fs::write(sam_path, generate_sam_template(&app_name))?;
    println!("\x1b[32m✔ Created AWS Lambda SAM template.yaml\x1b[0m");
    println!("  Build: `cargo lambda build --release --arm64` && `sam deploy`");
    Ok(())
}

fn generate_tauri_conf(app_name: &str) -> String {
    format!(
        r#"{{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "{app_name}",
  "version": "0.1.0",
  "identifier": "rs.yav.{ident}",
  "build": {{
    "devUrl": "http://127.0.0.1:3000",
    "frontendDist": "../dist"
  }},
  "app": {{
    "windows": [
      {{
        "title": "{app_name}",
        "width": 1200,
        "height": 800
      }}
    ]
  }}
}}
"#,
        ident = app_name.replace('-', "_")
    )
}

fn scaffold_tauri(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let app_name = detect_app_name();
    let tauri_dir = Path::new("src-tauri");
    let conf_path = tauri_dir.join("tauri.conf.json");
    if conf_path.exists() && !force {
        println!(
            "\x1b[33m⚠️ src-tauri/tauri.conf.json already exists. Use --force to overwrite.\x1b[0m"
        );
        return Ok(());
    }
    fs::create_dir_all(tauri_dir.join("src"))?;
    fs::write(&conf_path, generate_tauri_conf(&app_name))?;
    fs::write(
        tauri_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{app_name}-desktop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[build-dependencies]\ntauri-build = {{ version = \"2\", features = [] }}\n\n[dependencies]\ntauri = \"2\"\n"
        ),
    )?;
    fs::write(
        tauri_dir.join("build.rs"),
        "fn main() {\n    tauri_build::build();\n}\n",
    )?;
    fs::write(
        tauri_dir.join("src").join("main.rs"),
        "#![cfg_attr(not(debug_assertions), windows_subsystem = \"windows\")]\n\nfn main() {\n    tauri::Builder::default()\n        .run(tauri::generate_context!())\n        .expect(\"error while running tauri application\");\n}\n",
    )?;
    println!("\x1b[32m✔ Scaffolded Tauri v2 desktop wrapper in src-tauri/ (with build.rs & tauri-build)\x1b[0m");
    Ok(())
}

fn scaffold_mobile(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let app_name = detect_app_name();
    let mobile_dir = Path::new("mobile");
    let bridge_path = mobile_dir.join("yav-native-bridge.js");
    if bridge_path.exists() && !force {
        println!("\x1b[33m⚠️ mobile/yav-native-bridge.js already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    fs::create_dir_all(mobile_dir)?;
    fs::write(
        mobile_dir.join("mobile.config.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "appName": app_name,
            "appId": format!("rs.yav.{}", app_name.replace('-', "_")),
            "webDir": "../dist",
            "capabilities": ["camera", "geolocation", "pushNotifications"]
        }))?,
    )?;
    fs::write(
        &bridge_path,
        r#"// Yav Mobile WebView Native Capability Bridge
window.YavNative = {
    getPosition: () => new Promise((res, rej) =>
        navigator.geolocation ? navigator.geolocation.getCurrentPosition(res, rej) : rej("No GPS")),
    capturePhoto: () => navigator.mediaDevices?.getUserMedia({ video: true }),
    requestPushPermission: () => Notification?.requestPermission()
};
"#,
    )?;
    fs::write(
        mobile_dir.join("README.md"),
        format!(
            "# {app_name} Mobile WebView Wrapper\n\n1. Export the static web bundle: `yav export --output dist --no-sitemap`\n2. Point Capacitor (`npx cap init` with `webDir: \"../dist\"`) or native WKWebView/WebView at `../dist` and load `yav-native-bridge.js`.\n"
        ),
    )?;
    println!("\x1b[32m✔ Scaffolded Mobile WebView bridge + README in mobile/\x1b[0m");
    Ok(())
}

fn scaffold_tui(force: bool) -> Result<(), Box<dyn std::error::Error>> {
    let tui_path = Path::new("src").join("bin").join("tui.rs");
    if tui_path.exists() && !force {
        println!("\x1b[33m⚠️ src/bin/tui.rs already exists. Use --force to overwrite.\x1b[0m");
        return Ok(());
    }
    if let Some(parent) = tui_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        &tui_path,
        r#"//! Terminal UI runner reusing yav-core VDOM nodes via `render_to_tui_lines`.
use std::io::{self, BufRead, Write};
use yav::prelude::*;

fn render_dashboard(selected: usize) -> Node {
    let items = ["Dashboard Overview", "Routes & SEO Status", "Exit TUI"];
    let rows: Vec<Node> = items
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let marker = if i == selected { "▶ " } else { "  " };
            Node::Element(Element::new("li").child(Node::text(format!("{marker}[{}] {label}", i + 1))))
        })
        .collect();

    rsx! {
        <section>
            <h1>"Yav Terminal Mode"</h1>
            <ul>{rows}</ul>
            <p>"Enter 1-3 + Enter, or 'q' to quit."</p>
        </section>
    }
}

fn main() -> io::Result<()> {
    let mut selected = 0usize;
    let stdin = io::stdin();
    let mut input = String::new();
    loop {
        print!("\x1b[2J\x1b[H");
        let view = render_dashboard(selected);
        for line in render_to_tui_lines(&view) {
            let prefix = "  ".repeat(line.indent);
            println!("{prefix}{}", line.text);
        }
        print!("\n> ");
        io::stdout().flush()?;
        input.clear();
        if stdin.lock().read_line(&mut input)? == 0 {
            break;
        }
        match input.trim() {
            "q" | "quit" | "exit" | "3" => break,
            "1" => selected = 0,
            "2" => selected = 1,
            _ => {}
        }
    }
    Ok(())
}
"#,
    )?;
    println!("\x1b[32m✔ Scaffolded interactive TUI runner at src/bin/tui.rs (`cargo run --bin tui`)\x1b[0m");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deploy_generators() {
        let render = generate_render_yaml("my-saas");
        assert!(render.contains("name: my-saas"));
        assert!(render.contains("healthCheckPath: /healthz"));

        let wrangler = generate_wrangler_toml("my-saas");
        assert!(wrangler.contains("name = \"my-saas\""));
        assert!(wrangler.contains("[[containers]]"));

        let caddy = generate_caddyfile("my-saas");
        assert!(caddy.contains("reverse_proxy 127.0.0.1:3000"));
        assert!(caddy.contains("encode zstd gzip"));

        let dockerfile = generate_dockerfile("my-saas");
        assert!(dockerfile.contains("FROM rust:1.94-slim-bookworm AS builder"));
        assert!(dockerfile.contains("FROM debian:bookworm-slim AS runtime"));
        assert!(dockerfile.contains("/app/my-saas"));
        assert!(dockerfile.contains("HEALTHCHECK"));
        assert!(dockerfile.contains("curl -fsS http://127.0.0.1:3000/healthz"));
        assert!(!dockerfile.contains("/dev/tcp"));
        assert!(dockerfile.contains("mkdir -p /app/data"));
        assert!(dockerfile.contains("USER yav"));

        let compose = generate_compose_yml("my-saas");
        assert!(compose.contains("my-saas:"));
        assert!(compose.contains("3000:3000"));
        assert!(compose.contains("SESSION_SECRET"));
        assert!(!compose.contains("changeme-in-production"));
    }
}
