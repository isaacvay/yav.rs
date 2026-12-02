//! Authenticated SaaS Workspace Shell coded in idiomatic Yav.rs `rsx!`.

use yav::prelude::*;

use crate::auth::CurrentUser;
use crate::models::{AuditEntry, SaasProject};

#[derive(Clone, Default)]
pub struct WorkspaceLayoutProps {
    pub current_path: String,
    pub user: Option<CurrentUser>,
    pub project: Option<SaasProject>,
    pub ticket_count: usize,
    pub logs: Vec<AuditEntry>,
    pub csrf_token: String,
    pub children: Vec<Node>,
}

#[component]
pub fn WorkspaceLayout(props: WorkspaceLayoutProps) -> Node {
    let current = props.current_path.as_str();
    let project_name = props
        .project
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Yav Cloud Core".to_string());
    let user_name = props
        .user
        .as_ref()
        .map(|u| u.name.clone())
        .unwrap_or_else(|| "Guest".to_string());
    let user_email = props
        .user
        .as_ref()
        .map(|u| u.email.clone())
        .unwrap_or_default();
    let user_role = props
        .user
        .as_ref()
        .map(|u| u.role.clone())
        .unwrap_or_else(|| "member".to_string());

    let page_title = match current {
        "/app" => "Overview",
        "/app/board" => "Kanban Board",
        "/app/issues" => "Issues & Reports",
        "/app/budget" => "Sprint Budget",
        "/app/billing" => "Plans & Billing",
        "/app/settings" => "Workspace Settings",
        _ => "Workspace",
    };

    let team_avatars = vec![
        AvatarGroupItem::new("Isaac Yav"),
        AvatarGroupItem::new("Alex Rivera"),
        AvatarGroupItem::new(&user_name),
        AvatarGroupItem::new("Ops Bot"),
    ];

    let inbox_items: Vec<NotificationItem> = props
        .logs
        .iter()
        .rev()
        .take(4)
        .map(|log| {
            NotificationItem::new(
                &log.actor,
                format!("{} {}", log.action, log.target),
                &log.created_at,
            )
        })
        .collect();

    let devtools = DevTools::new(current)
        .total_routes(15)
        .cache_status("DYNAMIC")
        .render();

    rsx! {
        <div class="min-h-screen bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100 flex">
            <Head>
                <meta name="csrf-token" content={props.csrf_token.clone()} />
                <link rel="icon" type="image/svg+xml" href="/public/favicon.svg" />
                <link rel="stylesheet" href="/public/styles.css" />
            </Head>

            // Fixed left SaaS navigation rail (single source of truth for nav on desktop)
            <aside class="saas-sidebar hidden lg:flex lg:w-64 lg:flex-col lg:shrink-0 border-r border-slate-200/80 dark:border-slate-800/80 bg-white dark:bg-slate-900/90">
                <div class="h-16 px-5 border-b border-slate-200/80 dark:border-slate-800/80 flex items-center justify-between gap-2">
                    <a href="/app" class="flex items-center gap-2.5 font-bold text-base tracking-tight text-slate-900 dark:text-white truncate">
                        <span class="inline-flex h-8 w-8 items-center justify-center rounded-lg bg-indigo-600/10 border border-indigo-500/20 shrink-0">
                            <img src="/public/favicon.svg" class="w-4 h-4" alt="Yav" />
                        </span>
                        <span class="truncate">{project_name.clone()}</span>
                    </a>
                </div>

                <div class="flex-1 p-3 overflow-y-auto space-y-4">
                    <div>
                        <div class="px-3 pb-1.5 text-[11px] font-semibold uppercase tracking-wider text-slate-400 dark:text-slate-500">
                            "Workspace"
                        </div>
                        <Sidebar>
                            {sidebar_item("Overview", "/app").active(current == "/app").render()}
                            {sidebar_item("Kanban Board", "/app/board").active(current == "/app/board").badge(props.ticket_count.to_string()).render()}
                            {sidebar_item("Issues & Reports", "/app/issues").active(current == "/app/issues").render()}
                            {sidebar_item("Sprint Budget", "/app/budget").active(current == "/app/budget").render()}
                        </Sidebar>
                    </div>

                    <div>
                        <div class="px-3 pb-1.5 text-[11px] font-semibold uppercase tracking-wider text-slate-400 dark:text-slate-500">
                            "Organization"
                        </div>
                        <Sidebar>
                            {sidebar_item("Plans & Billing", "/app/billing").active(current == "/app/billing").render()}
                            {sidebar_item("Settings", "/app/settings").active(current == "/app/settings").render()}
                            {sidebar_item("GraphQL IDE", "/graphql").render()}
                        </Sidebar>
                    </div>
                </div>

                <div class="p-4 border-t border-slate-200/80 dark:border-slate-800/80 space-y-2.5 text-xs bg-slate-50/60 dark:bg-slate-900">
                    <div class="flex items-center justify-between gap-2">
                        <span class="font-semibold text-slate-900 dark:text-white truncate">{user_name}</span>
                        <Badge variant="info" pill label={Some(user_role)} />
                    </div>
                    <div class="text-slate-500 dark:text-slate-400 truncate font-mono text-[11px]">{user_email}</div>
                    <form method="post" action="/logout">
                        {csrf_field(&props.csrf_token)}
                        <button type="submit" class="w-full text-left rounded-lg px-2.5 py-1.5 text-rose-600 dark:text-rose-400 font-medium hover:bg-rose-50 dark:hover:bg-rose-950/40 transition-colors">
                            "Sign out →"
                        </button>
                    </form>
                </div>
            </aside>

            // Main content shell
            <div class="flex-1 flex flex-col min-w-0">
                <header class="sticky top-0 z-40 h-16 px-5 sm:px-8 border-b border-slate-200/80 dark:border-slate-800/80 bg-white/85 dark:bg-slate-950/85 backdrop-blur-md flex items-center justify-between gap-4">
                    <div class="flex items-center gap-3 min-w-0">
                        <a href="/app" class="lg:hidden flex items-center gap-2 font-bold text-sm text-slate-900 dark:text-white">
                            <img src="/public/favicon.svg" class="w-5 h-5" alt="Yav" />
                            <span>{project_name}</span>
                        </a>
                        <div class="hidden sm:flex items-center gap-2 text-sm">
                            <span class="text-slate-400 dark:text-slate-500">"Workspace"</span>
                            <span class="text-slate-300 dark:text-slate-700">"/"</span>
                            <span class="font-semibold text-slate-900 dark:text-white">{page_title}</span>
                        </div>
                        <div class="hidden md:block pl-2">
                            <StatusDot state={ServiceState::Operational} label="SQLite Live" />
                        </div>
                    </div>

                    <div class="flex items-center gap-3 shrink-0">
                        <AvatarGroup max_visible={3} items={team_avatars} />
                        <NotificationCenter id="ws-inbox" items={inbox_items} />
                        <ThemeSelector />
                    </div>
                </header>

                // Zero-JS responsive navigation bar for <lg viewports
                <nav class="lg:hidden border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 px-4 py-2 flex items-center gap-2 overflow-x-auto text-xs font-medium">
                    <a href="/app" class="px-2.5 py-1.5 rounded-lg whitespace-nowrap hover:bg-slate-100 dark:hover:bg-slate-800">"Overview"</a>
                    <a href="/app/board" class="px-2.5 py-1.5 rounded-lg whitespace-nowrap hover:bg-slate-100 dark:hover:bg-slate-800">"Board"</a>
                    <a href="/app/issues" class="px-2.5 py-1.5 rounded-lg whitespace-nowrap hover:bg-slate-100 dark:hover:bg-slate-800">"Issues"</a>
                    <a href="/app/budget" class="px-2.5 py-1.5 rounded-lg whitespace-nowrap hover:bg-slate-100 dark:hover:bg-slate-800">"Budget"</a>
                    <a href="/app/billing" class="px-2.5 py-1.5 rounded-lg whitespace-nowrap hover:bg-slate-100 dark:hover:bg-slate-800">"Billing"</a>
                    <a href="/app/settings" class="px-2.5 py-1.5 rounded-lg whitespace-nowrap hover:bg-slate-100 dark:hover:bg-slate-800">"Settings"</a>
                </nav>

                <main class="flex-1 w-full max-w-7xl mx-auto p-5 sm:p-8 pb-20 space-y-6">
                    <AnnouncementBanner
                        id="ws-release-banner"
                        message="Live SQLite persistence active — GraphQL SSE & LexoRank drag-and-drop connected."
                        cta_label="Open GraphQL IDE"
                        cta_href="/graphql"
                    />
                    {props.children}
                </main>
            </div>

            {devtools}
        </div>
    }
}
