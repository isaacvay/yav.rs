//! Typed `#[derive(FromFormData)]` form contracts & request validation for SaaS Tracker.

use yav::prelude::*;

#[derive(Debug, FromFormData)]
pub struct LoginForm {
    #[form(required, email = "Please enter a valid work email address.")]
    pub email: String,
    #[form(required = "Password is required.")]
    pub password: String,
}

#[derive(Debug, FromFormData)]
pub struct RegisterForm {
    #[form(required = "Full name is required.", min_length = 2)]
    pub name: String,
    #[form(required, email = "Please enter a valid work email address.")]
    pub email: String,
    #[form(
        required,
        min_length = 8,
        message = "Password must be at least 8 characters."
    )]
    pub password: String,
}

#[derive(Debug, FromFormData)]
pub struct CreateTicketForm {
    #[form(required = "Ticket title is required.", min_length = 2)]
    pub title: String,
    pub priority: Option<String>,
    pub assignee: Option<String>,
    #[form(min = 1, max = 500)]
    pub estimate_hours: Option<i64>,
}

#[derive(Debug, FromFormData)]
pub struct CommentForm {
    #[form(min = 1)]
    pub ticket_id: i64,
    #[form(required = "Comment cannot be empty.")]
    pub body: String,
}

#[derive(Debug, FromFormData)]
pub struct DeleteTicketForm {
    #[form(min = 1)]
    pub id: i64,
}

#[derive(Debug, FromFormData)]
pub struct SettingsForm {
    #[form(required = "Workspace name is required.", min_length = 2)]
    pub name: String,
    pub accent_color: Option<String>,
    pub tags: Option<String>,
    #[form(min = 100)]
    pub monthly_budget_usd: Option<i64>,
}
