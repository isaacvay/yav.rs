//! Public marketing and authentication layout shell (0 B client JS).

use yav::prelude::*;

#[derive(Clone, Default)]
pub struct AppLayoutProps {
    pub project_name: String,
    pub accent_color: String,
    pub children: Vec<Node>,
}

#[component]
pub fn AppLayout(props: AppLayoutProps) -> Node {
    let brand = if props.project_name.is_empty() {
        "Yav Cloud Tracker".to_string()
    } else {
        props.project_name.clone()
    };

    rsx! {
        <div class="min-h-screen bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100 flex flex-col">
            <Head>
                <meta name="theme-color" content="#4f46e5" />
                <link rel="icon" type="image/svg+xml" href="/public/favicon.svg" />
                <link rel="stylesheet" href="/public/styles.css" />
            </Head>

            <header class="sticky top-0 z-40 border-b border-slate-200/80 dark:border-slate-800/80 bg-white/85 dark:bg-slate-950/85 backdrop-blur-md">
                <div class="max-w-7xl mx-auto px-6 h-16 flex items-center justify-between gap-4">
                    <div class="flex items-center gap-4 min-w-0">
                        <a href="/" class="flex items-center gap-2.5 font-bold text-base sm:text-lg tracking-tight text-slate-900 dark:text-white shrink-0">
                            <span class="inline-flex h-8 w-8 items-center justify-center rounded-lg bg-indigo-600/10 border border-indigo-500/20">
                                <img src="/public/favicon.svg" class="w-5 h-5" alt="Yav logo" />
                            </span>
                            <span>{brand}</span>
                        </a>
                        <div class="hidden md:block">
                            <StatusDot state={ServiceState::Operational} label="All clusters operational" />
                        </div>
                    </div>
                    <nav class="flex items-center gap-2 sm:gap-4 shrink-0">
                        <a href="/about" class="px-2.5 py-1.5 rounded-lg text-sm font-medium text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white hover:bg-slate-100 dark:hover:bg-slate-900 transition-colors">
                            "Architecture"
                        </a>
                        <a href="/graphql" class="hidden sm:inline-block px-2.5 py-1.5 rounded-lg text-sm font-medium text-slate-600 dark:text-slate-300 hover:text-slate-900 dark:hover:text-white hover:bg-slate-100 dark:hover:bg-slate-900 transition-colors">
                            "GraphQL"
                        </a>
                        <a href="/login" class="px-3 py-1.5 rounded-lg text-sm font-semibold text-slate-700 dark:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-900 transition-colors">
                            "Sign In"
                        </a>
                        <Button href="/register" variant="primary" size="sm" label="Create Workspace" />
                    </nav>
                </div>
            </header>

            <main class="flex-1">
                {props.children}
            </main>

            <footer class="border-t border-slate-200/80 dark:border-slate-800/80 bg-white dark:bg-slate-950 py-8 px-6">
                <div class="max-w-7xl mx-auto flex flex-col sm:flex-row items-center justify-between gap-4 text-xs text-slate-500 dark:text-slate-400">
                    <div class="flex items-center gap-2 font-medium text-slate-700 dark:text-slate-300">
                        <img src="/public/favicon.svg" class="w-4 h-4" alt="Yav" />
                        <span>"Yav SaaS Tracker · Zero-WASM Full-Stack Rust"</span>
                    </div>
                    <div class="flex items-center gap-4">
                        <a href="/about" class="hover:text-slate-900 dark:hover:text-white">"Architecture"</a>
                        <a href="/graphql" class="hover:text-slate-900 dark:hover:text-white">"GraphQL"</a>
                        <a href="/health" class="hover:text-slate-900 dark:hover:text-white">"Health"</a>
                        <a href="/login" class="hover:text-slate-900 dark:hover:text-white">"Workspace"</a>
                    </div>
                </div>
            </footer>
        </div>
    }
}
