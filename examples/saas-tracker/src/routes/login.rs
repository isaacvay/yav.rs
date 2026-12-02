use axum::{extract::Request, response::Response};
use yav::prelude::*;

use crate::auth::{
    authenticate_credentials, csrf_from_req, db_from_req, page_html, parse_form, set_user_session,
    CurrentUser,
};
use crate::forms::LoginForm;
use crate::layouts::*;

fn login_view(csrf: &str, error_msg: Option<&str>) -> Node {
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
                            "Sign in to Yav Cloud"
                        </h1>
                        <p class="text-xs text-slate-500 dark:text-slate-400">
                            "Access your sprint board, budgets, exports & workspace settings."
                        </p>
                    </div>

                    <div class="rounded-xl border border-indigo-200/80 dark:border-indigo-900/60 bg-indigo-50/70 dark:bg-indigo-950/30 px-4 py-3 text-xs space-y-1">
                        <div class="font-semibold text-indigo-900 dark:text-indigo-200">"Pre-filled Demo Admin Credentials"</div>
                        <div class="font-mono text-indigo-700 dark:text-indigo-300">
                            "demo@yav.rs  ·  yav-saas-2026"
                        </div>
                    </div>

                    {err_banner}

                    <form method="post" action="/login" class="space-y-4">
                        {csrf_field(csrf)}
                        <div class="space-y-1.5">
                            <label class="block text-xs font-semibold uppercase tracking-wide text-slate-600 dark:text-slate-300">"Work Email"</label>
                            <input
                                type="email"
                                name="email"
                                value="demo@yav.rs"
                                required
                                class="w-full rounded-xl border px-3.5 py-2.5 text-sm"
                            />
                        </div>
                        <div class="space-y-1.5">
                            <label class="block text-xs font-semibold uppercase tracking-wide text-slate-600 dark:text-slate-300">"Password"</label>
                            <input
                                type="password"
                                name="password"
                                value="yav-saas-2026"
                                required
                                class="w-full rounded-xl border px-3.5 py-2.5 text-sm"
                            />
                        </div>
                        <Button btn_type="submit" variant="primary" size="lg" label="Sign In to Workspace →" class="w-full justify-center" />
                    </form>

                    <div class="pt-4 border-t border-slate-200 dark:border-slate-800 flex items-center justify-between text-xs text-slate-500 dark:text-slate-400">
                        <span>"HMAC CSRF + Argon2id protected"</span>
                        <a href="/register" class="text-indigo-600 dark:text-indigo-400 font-semibold hover:underline">
                            "Create an account →"
                        </a>
                    </div>
                </div>
            </div>
        </AppLayout>
    }
}

pub async fn get(req: Request) -> Response {
    if CurrentUser::from_request(&req).is_some() {
        return redirect("/app");
    }
    let csrf = csrf_from_req(&req);
    page_html(
        login_view(&csrf, None),
        "Sign In — Yav SaaS Tracker",
        StatusCode::OK,
    )
}

pub async fn post(req: Request) -> Response {
    let db = db_from_req(&req);
    let csrf = csrf_from_req(&req);
    let session = req.extensions().get::<Session>().cloned();
    let _ = set_user_session;

    let form = match parse_form::<LoginForm>(req).await {
        Ok(f) => f,
        Err(msg) => {
            return page_html(
                login_view(&csrf, Some(&msg)),
                "Sign In — Yav SaaS Tracker",
                StatusCode::BAD_REQUEST,
            );
        }
    };

    match authenticate_credentials(db.as_ref(), &form.email, &form.password) {
        Ok(Some(user)) => {
            if let Some(s) = session {
                s.set("user_email", &user.email);
                s.set("user_name", &user.name);
                s.set("user_role", &user.role);
                s.set("user_plan", &user.plan);
            }
            redirect("/app")
        }
        Ok(None) => page_html(
            login_view(&csrf, Some("Invalid email or password.")),
            "Sign In — Yav SaaS Tracker",
            StatusCode::UNAUTHORIZED,
        ),
        Err(e) => page_html(
            login_view(&csrf, Some(&e)),
            "Sign In — Yav SaaS Tracker",
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}
