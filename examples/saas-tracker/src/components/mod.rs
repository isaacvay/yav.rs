//! Declarative `.yav` Single-File Components and `#[component]` blocks for SaaS Tracker.

use yav::prelude::*;

pub mod landing_hero {
    yav::yav_component!("src/components/LandingHero.yav");
}

pub mod stack_specs {
    yav::yav_component!("src/components/StackSpecs.yav");
}

pub use landing_hero::{LandingHero, LandingHeroProps};
pub use stack_specs::{StackSpecs, StackSpecsProps};

#[derive(Clone, Default)]
pub struct TicketQuickCardProps {
    pub id: i64,
    pub title: String,
    pub priority: String,
    pub estimate_hours: i64,
}

#[component]
pub fn TicketQuickCard(props: TicketQuickCardProps) -> Node {
    let href = format!("/app/tickets/{}", props.id);
    let filter_val = format!("{} {}", props.title, props.priority);
    let badge_label = format!("#{}", props.id);
    let meta = format!("{}h", props.estimate_hours);
    let badge_variant = match props.priority.as_str() {
        "Urgent" => "danger",
        "High" => "warning",
        "Low" => "default",
        _ => "info",
    };

    rsx! {
        <a
            href={href}
            data-filter={filter_val}
            class="kanban-quick-link saas-card px-4 py-3 text-xs flex items-center justify-between gap-3 hover:border-indigo-400 dark:hover:border-indigo-500 transition-all"
        >
            <span class="flex items-center gap-2.5 min-w-0">
                <strong class="font-mono text-indigo-600 dark:text-indigo-400 shrink-0">{badge_label}</strong>
                <span class="font-medium text-slate-900 dark:text-slate-100 truncate">{props.title}</span>
            </span>
            <span class="flex items-center gap-2 shrink-0">
                <Badge variant={Some(badge_variant.to_string())} pill label={Some(props.priority)} />
                <span class="text-slate-500 dark:text-slate-400 font-mono">{meta}</span>
            </span>
        </a>
    }
}
