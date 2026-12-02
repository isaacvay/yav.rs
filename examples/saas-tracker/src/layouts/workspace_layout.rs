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
    pub flash: Option<(bool, String)>,
    pub children: Vec<Node>,
}

fn nav_link_class(active: bool) -> &'static str {
    if active {
        "flex items-center justify-between gap-2.5 rounded-lg px-3 py-2 text-sm font-semibold bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300 transition-colors"
    } else {
        "flex items-center justify-between gap-2.5 rounded-lg px-3 py-2 text-sm font-medium text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800/70 hover:text-slate-900 dark:hover:text-white transition-colors"
    }
}

fn mobile_tab_class(active: bool) -> &'static str {
    if active {
        "px-3 py-1.5 rounded-lg whitespace-nowrap font-semibold bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300"
    } else {
        "px-3 py-1.5 rounded-lg whitespace-nowrap font-medium text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800"
    }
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

    let flash_banner = props.flash.as_ref().map(|(is_err, msg)| {
        let variant = if *is_err { "danger" } else { "success" };
        rsx! { <Alert variant={Some(variant.to_string())} message={Some(msg.clone())} dismissible={true} /> }
    });

    let devtools = if std::env::var("YAV_DEVTOOLS").is_ok_and(|v| v == "1") {
        Some(
            DevTools::new(current)
                .total_routes(15)
                .cache_status("DYNAMIC")
                .render(),
        )
    } else {
        None
    };

    let ticket_badge = props.ticket_count.to_string();
    let csrf_mobile = props.csrf_token.clone();

    rsx! {
        <div class="min-h-screen bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100 flex">
            <Head>
                <meta name="csrf-token" content={props.csrf_token.clone()} />
                <link rel="icon" type="image/svg+xml" href="/public/favicon.svg" />
                <link rel="stylesheet" href="/public/styles.css" />
                {anti_fouc_script()}
            </Head>

            // Fixed sticky left SaaS sidebar (single clean <nav>, no nested min-h-screen wrappers)
            <aside class="hidden lg:flex lg:w-64 lg:flex-col lg:shrink-0 lg:sticky lg:top-0 lg:h-screen border-r border-slate-200/80 dark:border-slate-800/80 bg-white dark:bg-slate-900/95">
                <div class="h-16 px-5 border-b border-slate-200/80 dark:border-slate-800/80 flex items-center gap-2.5 shrink-0">
                    <a href="/app" class="flex items-center gap-2.5 font-bold text-base tracking-tight text-slate-900 dark:text-white truncate">
                        <span class="inline-flex h-8 w-8 items-center justify-center rounded-lg bg-indigo-600/10 border border-indigo-500/20 shrink-0">
                            <img src="/public/favicon.svg" class="w-4 h-4" alt="Yav" />
                        </span>
                        <span class="truncate">{project_name.clone()}</span>
                    </a>
                </div>

                <nav aria-label="Workspace navigation" class="flex-1 px-3 py-4 overflow-y-auto space-y-6">
                    <div class="space-y-1">
                        <div class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-slate-400 dark:text-slate-500">
                            "Workspace"
                        </div>
                        <a href="/app" class={nav_link_class(current == "/app")}>
                            <span>"Overview"</span>
                        </a>
                        <a href="/app/board" class={nav_link_class(current == "/app/board")}>
                            <span>"Kanban Board"</span>
                            <span class="inline-flex items-center rounded-full bg-indigo-100 dark:bg-indigo-900/60 px-2 py-0.5 text-[11px] font-mono font-semibold text-indigo-700 dark:text-indigo-300">
                                {ticket_badge}
                            </span>
                        </a>
                        <a href="/app/issues" class={nav_link_class(current == "/app/issues")}>
                            <span>"Issues & Reports"</span>
                        </a>
                        <a href="/app/budget" class={nav_link_class(current == "/app/budget")}>
                            <span>"Sprint Budget"</span>
                        </a>
                    </div>

                    <div class="space-y-1">
                        <div class="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-slate-400 dark:text-slate-500">
                            "Organization"
                        </div>
                        <a href="/app/billing" class={nav_link_class(current == "/app/billing")}>
                            <span>"Plans & Billing"</span>
                        </a>
                        <a href="/app/settings" class={nav_link_class(current == "/app/settings")}>
                            <span>"Settings"</span>
                        </a>
                        <a href="/graphql" class={nav_link_class(false)}>
                            <span>"GraphQL IDE"</span>
                            <span class="text-[10px] font-mono text-slate-400">"SSE"</span>
                        </a>
                    </div>
                </nav>

                <div class="p-4 border-t border-slate-200/80 dark:border-slate-800/80 space-y-2.5 text-xs bg-slate-50/70 dark:bg-slate-900 shrink-0">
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
                        <a href="/app" class="lg:hidden flex items-center gap-2 font-bold text-sm text-slate-900 dark:text-white truncate">
                            <img src="/public/favicon.svg" class="w-5 h-5 shrink-0" alt="Yav" />
                            <span class="truncate">{project_name}</span>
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

                    <div class="flex items-center gap-2.5 sm:gap-3 shrink-0">
                        <div class="hidden sm:block">
                            <AvatarGroup max_visible={3} items={team_avatars} />
                        </div>
                        <NotificationCenter id="ws-inbox" items={inbox_items} />
                        <ThemeSelector />
                    </div>
                </header>

                // Zero-JS responsive navigation bar for <lg viewports (includes active state + GraphQL + Sign out)
                <nav aria-label="Mobile navigation" class="lg:hidden border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 px-4 py-2 flex items-center gap-1.5 overflow-x-auto text-xs">
                    <a href="/app" class={mobile_tab_class(current == "/app")}>"Overview"</a>
                    <a href="/app/board" class={mobile_tab_class(current == "/app/board")}>"Board"</a>
                    <a href="/app/issues" class={mobile_tab_class(current == "/app/issues")}>"Issues"</a>
                    <a href="/app/budget" class={mobile_tab_class(current == "/app/budget")}>"Budget"</a>
                    <a href="/app/billing" class={mobile_tab_class(current == "/app/billing")}>"Billing"</a>
                    <a href="/app/settings" class={mobile_tab_class(current == "/app/settings")}>"Settings"</a>
                    <a href="/graphql" class={mobile_tab_class(false)}>"GraphQL"</a>
                    <form method="post" action="/logout" class="ml-auto shrink-0">
                        {csrf_field(&csrf_mobile)}
                        <button type="submit" class="px-2.5 py-1.5 rounded-lg text-rose-600 dark:text-rose-400 font-semibold whitespace-nowrap hover:bg-rose-50 dark:hover:bg-rose-950/40">
                            "Sign out"
                        </button>
                    </form>
                </nav>

                <main class="flex-1 w-full max-w-7xl mx-auto p-5 sm:p-8 pb-14 space-y-6">
                    {flash_banner}
                    {props.children}
                </main>
            </div>

            {devtools}
        </div>
    }
}
