use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{csrf_from_req, db_from_req, page_html, parse_form};
use crate::forms::RegisterForm;
use crate::layouts::*;
use crate::models::register_user_with_audit;

fn register_view(csrf: &str, error_msg: Option<&str>) -> Node {
    let err_banner =
        error_msg.map(|msg| rsx! { <Alert variant="danger" message={Some(msg.to_string())} /> });

    rsx! {
        <AppLayout>
            <div class="flex items-center justify-center py-16 px-4">
                <div class="w-full max-w-md saas-card p-8 space-y-6">
                    <div class="space-y-2">
                        <a href="/" class="inline-flex items-center text-xs font-semibold text-indigo-600 dark:text-indigo-400 hover:underline">
                            "← Back to landing"
                        </a>
                        <h1 class="text-2xl font-bold tracking-tight text-slate-900 dark:text-white">
                            "Create Workspace Account"
                        </h1>
                        <p class="text-xs text-slate-500 dark:text-slate-400">
                            "Provisioned atomically in SQLite with a transactional audit entry."
                        </p>
                    </div>
                    {err_banner}
                    <form method="post" action="/register" class="space-y-4">
                        {csrf_field(csrf)}
                        <div class="space-y-1.5">
                            <label class="block text-xs font-semibold uppercase tracking-wide text-slate-600 dark:text-slate-300">"Full Name"</label>
                            <input type="text" name="name" placeholder="Jane Doe" required class="w-full rounded-xl border px-3.5 py-2.5 text-sm" />
                        </div>
                        <div class="space-y-1.5">
                            <label class="block text-xs font-semibold uppercase tracking-wide text-slate-600 dark:text-slate-300">"Work Email"</label>
                            <input type="email" name="email" placeholder="jane@acme.dev" required class="w-full rounded-xl border px-3.5 py-2.5 text-sm" />
                        </div>
                        <div class="space-y-1.5">
                            <label class="block text-xs font-semibold uppercase tracking-wide text-slate-600 dark:text-slate-300">"Password (min 8 chars)"</label>
                            <input type="password" name="password" minlength="8" placeholder="••••••••" required class="w-full rounded-xl border px-3.5 py-2.5 text-sm" />
                        </div>
                        <Button btn_type="submit" variant="primary" size="lg" label="Create Account →" class="w-full justify-center" />
                    </form>
                    <div class="pt-4 border-t border-slate-200 dark:border-slate-800 flex items-center justify-between text-xs text-slate-500 dark:text-slate-400">
                        <span>"Zero client JS · CSRF guarded"</span>
                        <a href="/login" class="text-indigo-600 dark:text-indigo-400 font-semibold hover:underline">
                            "Already have an account? →"
                        </a>
                    </div>
                </div>
            </div>
        </AppLayout>
    }
}

pub async fn get(req: Request) -> Response {
    let csrf = csrf_from_req(&req);
    page_html(
        register_view(&csrf, None),
        "Register — Yav SaaS Tracker",
        StatusCode::OK,
    )
}

pub async fn post(req: Request) -> Response {
    let db = db_from_req(&req);
    let csrf = csrf_from_req(&req);
    let session = req.extensions().get::<Session>().cloned();

    let form = match parse_form::<RegisterForm>(req).await {
        Ok(f) => f,
        Err(msg) => {
            return page_html(
                register_view(&csrf, Some(&msg)),
                "Register — Yav SaaS Tracker",
                StatusCode::BAD_REQUEST,
            );
        }
    };

    match register_user_with_audit(
        db.as_ref(),
        &form.email,
        &form.name,
        &form.password,
        "member",
    ) {
        Ok(()) => {
            if let Some(s) = session {
                s.set("user_email", form.email.trim().to_ascii_lowercase());
                s.set("user_name", form.name.trim());
                s.set("user_role", "member");
                s.set("user_plan", "Pro");
            }
            redirect("/app")
        }
        Err(e) => page_html(
            register_view(&csrf, Some(&e)),
            "Register — Yav SaaS Tracker",
            StatusCode::BAD_REQUEST,
        ),
    }
}
