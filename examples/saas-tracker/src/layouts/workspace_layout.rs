//! Authenticated multi-page SaaS Workspace Layout coded in idiomatic Yav.rs `rsx!`.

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
        .take(3)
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
        <div class="min-h-screen bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100">
            <Head>
                <meta name="csrf-token" content={props.csrf_token.clone()} />
                <link rel="icon" type="image/svg+xml" href="/public/favicon.svg" />
                <link rel="stylesheet" href="/public/styles.css" />
            </Head>

            <Navbar
                sticky={true}
                brand={Some(navbar_brand("/app").label(&project_name).render())}
                actions={Some(rsx! {
                    <div class="flex items-center gap-3">
                        <div class="hidden sm:block">
                            <StatusDot state={ServiceState::Operational} label="SQLite Live" />
                        </div>
                        <AvatarGroup max_visible={3} items={team_avatars} />
                        <NotificationCenter id="ws-inbox" items={inbox_items} />
                        <ThemeSelector />
                    </div>
                })}
            >
                {NavItem::new("Overview", "/app").active(current == "/app").render()}
                {NavItem::new("Board", "/app/board").active(current == "/app/board").render()}
                {NavItem::new("Issues", "/app/issues").active(current == "/app/issues").render()}
                {NavItem::new("Budget", "/app/budget").active(current == "/app/budget").render()}
                {NavItem::new("Billing", "/app/billing").active(current == "/app/billing").render()}
                {NavItem::new("Settings", "/app/settings").active(current == "/app/settings").render()}
            </Navbar>

            <div class="max-w-7xl mx-auto flex">
                <aside class="hidden lg:block w-64 shrink-0 border-r border-slate-200/80 dark:border-slate-800/80 bg-white/60 dark:bg-slate-900/40 min-h-[calc(100vh-4rem)]">
                    <Sidebar
                        footer={Some(rsx! {
                            <div class="pt-4 border-t border-slate-200 dark:border-slate-800 space-y-2.5 text-xs">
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
                        })}
                    >
                        {sidebar_item("Overview", "/app").active(current == "/app").render()}
                        {sidebar_item("Kanban Board", "/app/board").active(current == "/app/board").badge(props.ticket_count.to_string()).render()}
                        {sidebar_item("All Issues & Export", "/app/issues").active(current == "/app/issues").render()}
                        {sidebar_item("Sprint Budget Sheet", "/app/budget").active(current == "/app/budget").render()}
                        {sidebar_item("Plans & Quotas", "/app/billing").active(current == "/app/billing").render()}
                        {sidebar_item("Workspace Settings", "/app/settings").active(current == "/app/settings").render()}
                        {sidebar_item("GraphQL Explorer", "/graphql").render()}
                    </Sidebar>
                </aside>
                <main class="flex-1 p-5 sm:p-8 space-y-6 min-w-0">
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
