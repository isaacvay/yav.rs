use yav::prelude::*;

#[derive(Debug, Clone, PartialEq, Model)]
#[model(table = "users")]
pub struct SaasUser {
    #[model(primary_key)]
    pub id: i64,
    #[model(unique)]
    pub email: String,
    pub name: String,
    pub password_hash: String,
    pub role: String,
    pub plan: String,
}

#[derive(Debug, Clone, PartialEq, Model)]
#[model(table = "projects")]
pub struct SaasProject {
    #[model(primary_key)]
    pub id: i64,
    #[model(unique)]
    pub slug: String,
    pub name: String,
    pub accent_color: String,
    pub tags: String,
    pub monthly_budget_usd: i64,
}

#[derive(Debug, Clone, PartialEq, Model)]
#[model(table = "tickets")]
pub struct Ticket {
    #[model(primary_key)]
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub description: String,
    pub column_id: String,
    pub rank: String,
    pub priority: String,
    pub assignee: String,
    pub estimate_hours: i64,
}

#[derive(Debug, Clone, PartialEq, Model)]
#[model(table = "comments")]
pub struct TicketComment {
    #[model(primary_key)]
    pub id: i64,
    pub ticket_id: i64,
    pub author: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Model)]
#[model(table = "audit_logs")]
pub struct AuditEntry {
    #[model(primary_key)]
    pub id: i64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub created_at: String,
}

#[allow(clippy::too_many_arguments)]
#[transactional]
pub fn create_ticket_with_audit(
    db: &dyn DatabaseAdapter,
    actor: &str,
    title: &str,
    description: &str,
    priority: &str,
    column_id: &str,
    rank: &str,
    assignee: &str,
    estimate_hours: i64,
    simulate_failure: bool,
) -> Result<(), String> {
    let clean_title = title.trim();
    if clean_title.is_empty() {
        return Err("Ticket title cannot be empty".to_string());
    }
    let ticket = Ticket {
        id: 0,
        project_id: 1,
        title: clean_title.to_string(),
        description: description.trim().to_string(),
        column_id: column_id.to_string(),
        rank: rank.to_string(),
        priority: priority.to_string(),
        assignee: assignee.to_string(),
        estimate_hours: estimate_hours.max(1),
    };
    ticket.insert(db)?;

    if simulate_failure {
        return Err("Simulated failure after ticket insert (verifies rollback)".to_string());
    }

    let log = AuditEntry {
        id: 0,
        actor: actor.to_string(),
        action: "created ticket".to_string(),
        target: clean_title.to_string(),
        created_at: "just now".to_string(),
    };
    log.insert(db)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[transactional]
pub fn move_ticket_with_audit(
    db: &dyn DatabaseAdapter,
    actor: &str,
    card_id: i64,
    column_id: &str,
    rank: &str,
) -> Result<(), String> {
    let mut ticket =
        Ticket::find_by_id(db, card_id)?.ok_or_else(|| format!("Ticket #{card_id} not found"))?;
    ticket.column_id = column_id.to_string();
    ticket.rank = rank.to_string();
    ticket.update(db)?;

    let log = AuditEntry {
        id: 0,
        actor: actor.to_string(),
        action: format!("moved to {column_id}"),
        target: ticket.title,
        created_at: "just now".to_string(),
    };
    log.insert(db)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[transactional]
pub fn add_comment_with_audit(
    db: &dyn DatabaseAdapter,
    ticket_id: i64,
    author: &str,
    body: &str,
) -> Result<(), String> {
    let clean = body.trim();
    if clean.is_empty() {
        return Err("Comment body cannot be empty".to_string());
    }
    let ticket = Ticket::find_by_id(db, ticket_id)?
        .ok_or_else(|| format!("Ticket #{ticket_id} not found"))?;
    let comment = TicketComment {
        id: 0,
        ticket_id,
        author: author.to_string(),
        body: clean.to_string(),
        created_at: "just now".to_string(),
    };
    comment.insert(db)?;

    let log = AuditEntry {
        id: 0,
        actor: author.to_string(),
        action: "commented on".to_string(),
        target: ticket.title,
        created_at: "just now".to_string(),
    };
    log.insert(db)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[transactional]
pub fn delete_ticket_with_audit(
    db: &dyn DatabaseAdapter,
    actor: &str,
    ticket_id: i64,
) -> Result<(), String> {
    let ticket = Ticket::find_by_id(db, ticket_id)?
        .ok_or_else(|| format!("Ticket #{ticket_id} not found"))?;
    db.execute(
        "DELETE FROM comments WHERE ticket_id = $1",
        &[ticket_id.to_string()],
    )?;
    Ticket::delete_by_id(db, ticket_id)?;

    let log = AuditEntry {
        id: 0,
        actor: actor.to_string(),
        action: "deleted ticket".to_string(),
        target: ticket.title,
        created_at: "just now".to_string(),
    };
    log.insert(db)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[transactional]
pub fn register_user_with_audit(
    db: &dyn DatabaseAdapter,
    email: &str,
    name: &str,
    raw_password: &str,
    role: &str,
) -> Result<(), String> {
    let clean_email = email.trim().to_ascii_lowercase();
    if !clean_email.contains('@') || raw_password.len() < 8 {
        return Err("Valid email and password (>= 8 chars) are required".to_string());
    }
    let existing = SaasUser::select()
        .where_param("email", &clean_email)
        .fetch_all(db)?;
    if !existing.is_empty() {
        return Err("An account with this email already exists".to_string());
    }
    let hash = PasswordHasher::new().hash_password(raw_password);
    let user = SaasUser {
        id: 0,
        email: clean_email.clone(),
        name: name.trim().to_string(),
        password_hash: hash,
        role: role.to_string(),
        plan: "Pro".to_string(),
    };
    user.insert(db)?;

    let log = AuditEntry {
        id: 0,
        actor: name.trim().to_string(),
        action: "joined workspace".to_string(),
        target: clean_email,
        created_at: "just now".to_string(),
    };
    log.insert(db)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[transactional]
pub fn update_project_settings(
    db: &dyn DatabaseAdapter,
    actor: &str,
    name: &str,
    accent_color: &str,
    tags: &str,
    budget_usd: i64,
) -> Result<(), String> {
    let mut project = SaasProject::find_by_id(db, 1)?
        .ok_or_else(|| "Primary workspace project missing".to_string())?;
    project.name = name.trim().to_string();
    project.accent_color = accent_color.trim().to_string();
    project.tags = tags.trim().to_string();
    project.monthly_budget_usd = budget_usd.max(100);
    project.update(db)?;

    let log = AuditEntry {
        id: 0,
        actor: actor.to_string(),
        action: "updated settings for".to_string(),
        target: project.name,
        created_at: "just now".to_string(),
    };
    log.insert(db)?;
    Ok(())
}

/// Initialize the SQLite schema and seed realistic demo data idempotently.
pub fn init_schema(db: &SqliteDatabaseAdapter) -> Result<(), String> {
    SaasUser::migrate_up(db)?;
    SaasProject::migrate_up(db)?;
    Ticket::migrate_up(db)?;
    TicketComment::migrate_up(db)?;
    AuditEntry::migrate_up(db)?;

    if SaasUser::count(db)? == 0 {
        register_user_with_audit(db, "demo@yav.rs", "Isaac Yav", "yav-saas-2026", "admin")?;
        register_user_with_audit(
            db,
            "alex@yav.rs",
            "Alex Rivera",
            "member-pass-2026",
            "member",
        )?;
    }

    if SaasProject::count(db)? == 0 {
        let project = SaasProject {
            id: 0,
            slug: "yav-cloud".to_string(),
            name: "Yav Cloud Core".to_string(),
            accent_color: "#4f46e5".to_string(),
            tags: "rust, zero-wasm, ssr, sqlite".to_string(),
            monthly_budget_usd: 12_000,
        };
        project.insert(db)?;
    }

    if Ticket::count(db)? == 0 {
        create_ticket_with_audit(
            db,
            "Isaac Yav",
            "Enforce 0 B client JS on public landing pages",
            "Verify html_needs_micro_actions omits inline runtimes on pure SSR pages.",
            "High",
            "done",
            "a",
            "Isaac Yav",
            8,
            false,
        )?;
        create_ticket_with_audit(
            db,
            "Alex Rivera",
            "Wire SQLite transactional Model macros end-to-end",
            "Pin Sqlx PoolConnection and drop inside shared runtime.",
            "Urgent",
            "done",
            "b",
            "Alex Rivera",
            12,
            false,
        )?;
        create_ticket_with_audit(
            db,
            "Isaac Yav",
            "Stream GraphQL subscriptions over SSE",
            "Support graphql-sse event: next / complete frames in graphql_handler_at.",
            "High",
            "in_progress",
            "c",
            "Isaac Yav",
            6,
            false,
        )?;
        create_ticket_with_audit(
            db,
            "Alex Rivera",
            "Expand yav-ui catalog above 115 components",
            "Add AvatarGroup, PricingTable, QuotaBar, TreeView, CopyField, and SplitButton.",
            "Medium",
            "in_progress",
            "d",
            "Alex Rivera",
            10,
            false,
        )?;
        create_ticket_with_audit(
            db,
            "Isaac Yav",
            "Ship customer-facing CSV & Vector PDF reports",
            "Expose /app/issues_csv and /app/issues_pdf endpoints.",
            "Low",
            "todo",
            "e",
            "Isaac Yav",
            5,
            false,
        )?;

        add_comment_with_audit(
            db,
            3,
            "Alex Rivera",
            "Confirmed SSE subscription payloads pass selection projection cleanly.",
        )?;
    }

    Ok(())
}

pub fn load_workspace_snapshot(
    db: &SqliteDatabaseAdapter,
) -> Result<(SaasProject, Vec<Ticket>, Vec<AuditEntry>), String> {
    let project =
        SaasProject::find_by_id(db, 1)?.ok_or_else(|| "Workspace project missing".to_string())?;
    let tickets = Ticket::find_all(db, Some(200), None)?;
    let logs = AuditEntry::find_all(db, Some(50), None)?;
    Ok((project, tickets, logs))
}
