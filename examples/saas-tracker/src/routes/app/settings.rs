use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{db_from_req, flash_from_req, page_html, parse_form, CurrentUser, WorkspaceCtx};
use crate::forms::SettingsForm;
use crate::layouts::*;
use crate::models::update_project_settings;

pub async fn get(req: Request) -> Response {
    let flash = flash_from_req(&req);
    let ctx = match WorkspaceCtx::from_request(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let tags: Vec<String> = ctx
        .project
        .tags
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();

    let proj_name = ctx.project.name.clone();
    let accent_color = ctx.project.accent_color.clone();
    let budget_val = ctx.project.monthly_budget_usd.to_string();
    let ticket_count = ctx.tickets.len();
    let csrf_form = ctx.csrf.clone();

    let page = rsx! {
        <WorkspaceLayout
            current_path="/app/settings"
            user={Some(ctx.user)}
            project={Some(ctx.project)}
            ticket_count={ticket_count}
            logs={ctx.logs}
            csrf_token={ctx.csrf}
            flash={flash}
        >
            <div class="space-y-6">
                <div class="space-y-1">
                    <h1 class="text-2xl sm:text-3xl font-bold tracking-tight text-slate-900 dark:text-white">
                        "Workspace Settings"
                    </h1>
                    <p class="text-sm text-slate-500 dark:text-slate-400">
                        "Persisted directly to SQLite table `projects` via `#[transactional]`."
                    </p>
                </div>

                <div class="grid grid-cols-1 lg:grid-cols-3 gap-6 items-start">
                    <form
                        method="post"
                        action="/app/settings"
                        class="lg:col-span-2 saas-card p-6 space-y-5"
                    >
                        {csrf_field(&csrf_form)}
                        <div class="space-y-1.5">
                            <label class="block text-xs font-semibold uppercase tracking-wide text-slate-600 dark:text-slate-300">"Workspace Name"</label>
                            <input type="text" name="name" value={proj_name} required class="w-full rounded-xl border px-3.5 py-2.5 text-sm" />
                        </div>
                        <ColorPicker
                            name="accent_color"
                            label="Workspace Accent Color"
                            value={accent_color}
                        />
                        <TagInput
                            name="tags"
                            label="Workspace Topics"
                            tags={tags}
                        />
                        <div class="space-y-1.5">
                            <label class="block text-xs font-semibold uppercase tracking-wide text-slate-600 dark:text-slate-300">"Monthly Budget (USD)"</label>
                            <input type="number" name="monthly_budget_usd" value={budget_val} min="100" class="w-full rounded-xl border px-3.5 py-2.5 text-sm" />
                        </div>
                        <Button btn_type="submit" variant="primary" label="Save Workspace Settings" />
                    </form>

                    <div class="space-y-6">
                        <div class="saas-card p-5 space-y-3">
                            <h2 class="text-sm font-semibold text-slate-900 dark:text-white">"API Credentials"</h2>
                            <CopyField
                                label="Workspace Read/Write API Key"
                                value="yav_live_saas_demo_9f8a7c6b5e"
                                masked={true}
                            />
                        </div>
                        <div class="space-y-2.5">
                            <h2 class="text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400 px-1">
                                "Access Control"
                            </h2>
                            <TreeView
                                nodes={vec![
                                    TreeNode::new("RBAC Policy Tree")
                                        .badge("Zanzibar")
                                        .open(true)
                                        .child(TreeNode::new("admin").badge("read, write, delete, billing"))
                                        .child(TreeNode::new("member").badge("read, write")),
                                ]}
                            />
                        </div>
                    </div>
                </div>
            </div>
        </WorkspaceLayout>
    };

    page_html(page, "Settings — Yav SaaS Tracker", StatusCode::OK)
}

pub async fn post(req: Request) -> Response {
    let Some(user) = CurrentUser::from_request(&req) else {
        return redirect("/login");
    };
    if !user.is_admin() {
        return redirect(
            "/app/settings?error=Only+workspace+admins+can+update+workspace+settings.",
        );
    }
    let db = db_from_req(&req);
    let form = match parse_form::<SettingsForm>(req).await {
        Ok(f) => f,
        Err(e) => {
            let enc = e.replace(' ', "+");
            return redirect(&format!("/app/settings?error={enc}"));
        }
    };

    let color = form.accent_color.as_deref().unwrap_or("#4f46e5");
    let tags = form.tags.as_deref().unwrap_or("rust, ssr");
    let budget = form.monthly_budget_usd.unwrap_or(12_000);

    match update_project_settings(db.as_ref(), &user.name, &form.name, color, tags, budget) {
        Ok(()) => redirect("/app/settings?saved=1"),
        Err(e) => {
            let enc = e.replace(' ', "+");
            redirect(&format!("/app/settings?error={enc}"))
        }
    }
}
