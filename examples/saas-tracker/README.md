# Yav SaaS Tracker (`yav new saas-tracker`)

Multi-page full-stack SaaS issue & sprint tracker scaffolded with `yav new` and written idiomatically using `yav::auto_routes!`, `rsx!`, `#[component]`, `#[derive(Model)]`, and `#[transactional]`.

## Capabilities Demonstrated

- **Idiomatic Yav.rs Structure**: Generated via `yav new saas-tracker`, using `package.yavml`, `src/layouts/`, `src/components/`, and `src/routes/` automatically registered by `yav::auto_routes!(app)`.
- **Strict `0 B` Client JS Landing (`GET /`)**: Rendered with `rsx!`, `<AppLayout>`, `StatCard`, `StatusDot`, and `PricingTable::interactive(false)` with zero `<script>` tags.
- **Real Authentication & RBAC (`/login`, `/register`, `/logout`)**: `PasswordHasher` PBKDF2-HMAC verification, encrypted `Session` cookies, and HMAC `CsrfToken`. Demo admin: `demo@yav.rs` / `yav-saas-2026`.
- **SQLite ORM & `#[transactional]`**: 5 models (`SaasUser`, `SaasProject`, `Ticket`, `TicketComment`, `AuditEntry`) with atomic multi-table commits and rollbacks.
- **Workspace Overview (`/app`)**: KPI `StatCard`s, SVG `BarChart`, `DonutChart`, `Sparkline`, `QuotaBar`, `Countdown`, `NotificationCenter`, `AvatarGroup`, `ThemeSelector`, `ActivityFeed`, and `DevTools`.
- **Interactive Kanban & Ticket Details (`/app/board`, `/app/tickets/:id`)**: Drag-and-drop LexoRank reordering (`/app/board_move`), `yav:filter`, creation, deletion, and threaded comments.
- **DataGrid & Reports (`/app/issues`, `/app/issues_csv`, `/app/issues_pdf`)**: Searchable `DataGrid`, `TreeView`, `SplitButton`, RFC 4180 CSV (`CsvBuilder`), and `%PDF-1.4` (`PdfDocument`).
- **Spreadsheet (`/app/budget`), Billing (`/app/billing`), Settings (`/app/settings`), & GraphQL (`/graphql`)**.

## Run & Test

```bash
# Run end-to-end integration tests
cargo test --manifest-path examples/saas-tracker/Cargo.toml --offline

# Run locally (defaults to sqlite::memory:, or pass DATABASE_URL=sqlite://tracker.db?mode=rwc)
cargo run --manifest-path examples/saas-tracker/Cargo.toml
```
