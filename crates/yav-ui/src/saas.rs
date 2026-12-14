//! SaaS, Productivity & Enterprise UI Components.
//!
//! Ships 14 accessible, dark-mode-ready server-rendered components with
//! zero-JS defaults and opt-in `yav:*` progressive interactivity:
//! - [`AvatarGroup`]
//! - [`StatusDot`]
//! - [`QuotaBar`]
//! - [`KeyValueList`]
//! - [`CopyField`]
//! - [`TagInput`]
//! - [`ColorPicker`]
//! - [`AnnouncementBanner`]
//! - [`NotificationCenter`]
//! - [`ActivityFeed`]
//! - [`PricingTable`]
//! - [`TreeView`]
//! - [`SplitButton`]
//! - [`Countdown`]

use yav_core::{escape_url, Component, Element, Node};

use crate::utils::merge_classes;

// ─────────────────────────────────────────────────────────────────────────────
// 1. AvatarGroup
// ─────────────────────────────────────────────────────────────────────────────

/// A member avatar item displayed inside [`AvatarGroup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarGroupItem {
    pub name: String,
    pub src: Option<String>,
}

impl AvatarGroupItem {
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            src: None,
        }
    }

    #[must_use]
    pub fn src(mut self, src: impl Into<String>) -> Self {
        self.src = Some(src.into());
        self
    }
}

/// Overlapping stack of user avatars with automatic `+N` overflow badge.
#[derive(Debug, Clone)]
pub struct AvatarGroup {
    items: Vec<AvatarGroupItem>,
    max_visible: usize,
    class: String,
}

#[must_use]
pub fn avatar_group() -> AvatarGroup {
    AvatarGroup::new()
}

impl Default for AvatarGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl AvatarGroup {
    #[must_use]
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            max_visible: 4,
            class: String::new(),
        }
    }

    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = AvatarGroupItem>) -> Self {
        self.items.extend(items);
        self
    }

    #[must_use]
    pub fn max_visible(mut self, max: usize) -> Self {
        self.max_visible = max.max(1);
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for AvatarGroup {
    fn render(&self) -> Node {
        let mut root = Element::new("div")
            .attr(
                "class",
                merge_classes(&["yav-avatar-group flex items-center -space-x-2", &self.class]),
            )
            .attr("role", "group")
            .attr("aria-label", "Team members");

        let shown = self.items.iter().take(self.max_visible);
        for item in shown {
            let initials: String = item
                .name
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .take(2)
                .collect::<String>()
                .to_uppercase();
            if let Some(ref src) = item.src {
                if let Some(safe_src) = escape_url(src) {
                    root = root.child(Node::Element(
                        Element::new("img")
                            .attr("src", safe_src)
                            .attr("alt", &item.name)
                            .attr("title", &item.name)
                            .attr(
                                "class",
                                "inline-block h-8 w-8 rounded-full object-cover ring-2 ring-white dark:ring-slate-900",
                            ),
                    ));
                    continue;
                }
            }
            root = root.child(Node::Element(
                Element::new("span")
                    .attr("title", &item.name)
                    .attr(
                        "class",
                        "inline-flex h-8 w-8 items-center justify-center rounded-full bg-indigo-600 text-xs font-semibold text-white ring-2 ring-white dark:ring-slate-900",
                    )
                    .child(Node::Text(initials)),
            ));
        }

        let overflow = self.items.len().saturating_sub(self.max_visible);
        if overflow > 0 {
            root = root.child(Node::Element(
                Element::new("span")
                    .attr(
                        "class",
                        "inline-flex h-8 w-8 items-center justify-center rounded-full bg-slate-200 dark:bg-slate-700 text-xs font-medium text-slate-700 dark:text-slate-200 ring-2 ring-white dark:ring-slate-900",
                    )
                    .child(Node::Text(format!("+{overflow}"))),
            ));
        }

        Node::Element(root)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. StatusDot
// ─────────────────────────────────────────────────────────────────────────────

/// Operational health status level for [`StatusDot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServiceState {
    #[default]
    Operational,
    Degraded,
    Outage,
    Offline,
}

/// Live service health indicator dot with optional pulse animation and label.
#[derive(Debug, Clone)]
pub struct StatusDot {
    state: ServiceState,
    label: Option<String>,
    pulse: bool,
    class: String,
}

#[must_use]
pub fn status_dot(state: ServiceState) -> StatusDot {
    StatusDot {
        state,
        label: None,
        pulse: matches!(state, ServiceState::Operational),
        class: String::new(),
    }
}

impl StatusDot {
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn pulse(mut self, pulse: bool) -> Self {
        self.pulse = pulse;
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for StatusDot {
    fn render(&self) -> Node {
        let (dot_cls, ping_cls, default_lbl) = match self.state {
            ServiceState::Operational => ("bg-emerald-500", "bg-emerald-400", "Operational"),
            ServiceState::Degraded => ("bg-amber-500", "bg-amber-400", "Degraded"),
            ServiceState::Outage => ("bg-rose-500", "bg-rose-400", "Outage"),
            ServiceState::Offline => ("bg-slate-400", "bg-slate-300", "Offline"),
        };

        let mut dot_wrap = Element::new("span").attr("class", "relative flex h-2.5 w-2.5");
        if self.pulse {
            dot_wrap = dot_wrap.child(Node::Element(Element::new("span").attr(
                "class",
                format!(
                    "animate-ping absolute inline-flex h-full w-full rounded-full opacity-75 {ping_cls}"
                ),
            )));
        }
        dot_wrap = dot_wrap.child(Node::Element(Element::new("span").attr(
            "class",
            format!("relative inline-flex rounded-full h-2.5 w-2.5 {dot_cls}"),
        )));

        let label_text = self.label.as_deref().unwrap_or(default_lbl);
        Node::Element(
            Element::new("span")
                .attr(
                    "class",
                    merge_classes(&[
                        "yav-status-dot inline-flex items-center gap-2 text-xs font-medium text-slate-700 dark:text-slate-300",
                        &self.class,
                    ]),
                )
                .attr("role", "status")
                .child(Node::Element(dot_wrap))
                .child(Node::Element(
                    Element::new("span").child(Node::text(label_text)),
                )),
        )
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 3. QuotaBar
// ─────────────────────────────────────────────────────────────────────────────

/// Resource usage quota meter with automatic color thresholds.
#[derive(Debug, Clone)]
pub struct QuotaBar {
    label: String,
    used: u64,
    limit: u64,
    unit: String,
    class: String,
}

#[must_use]
pub fn quota_bar(label: impl Into<String>, used: u64, limit: u64) -> QuotaBar {
    QuotaBar {
        label: label.into(),
        used,
        limit: limit.max(1),
        unit: String::new(),
        class: String::new(),
    }
}

impl QuotaBar {
    #[must_use]
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for QuotaBar {
    fn render(&self) -> Node {
        let pct = ((self.used as f64 / self.limit as f64) * 100.0).clamp(0.0, 100.0);
        let fill_cls = if pct >= 90.0 {
            "bg-rose-500"
        } else if pct >= 75.0 {
            "bg-amber-500"
        } else {
            "bg-indigo-600"
        };
        let suffix = if self.unit.is_empty() {
            String::new()
        } else {
            format!(" {}", self.unit)
        };

        Node::Element(
            Element::new("div")
                .attr(
                    "class",
                    merge_classes(&["yav-quota-bar space-y-1.5", &self.class]),
                )
                .child(Node::Element(
                    Element::new("div")
                        .attr("class", "flex items-center justify-between text-xs")
                        .child(Node::Element(
                            Element::new("span")
                                .attr("class", "font-medium text-slate-700 dark:text-slate-200")
                                .child(Node::Text(self.label.clone())),
                        ))
                        .child(Node::Element(
                            Element::new("span")
                                .attr("class", "text-slate-500 dark:text-slate-400 font-mono")
                                .child(Node::Text(format!(
                                    "{} / {}{suffix} ({:.0}%)",
                                    self.used, self.limit, pct
                                ))),
                        )),
                ))
                .child(Node::Element(
                    Element::new("div")
                        .attr("role", "progressbar")
                        .attr("aria-valuenow", self.used.to_string())
                        .attr("aria-valuemax", self.limit.to_string())
                        .attr(
                            "class",
                            "h-2 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-slate-800",
                        )
                        .child(Node::Element(
                            Element::new("div")
                                .attr("class", format!("h-full rounded-full {fill_cls}"))
                                .attr("style", format!("width: {pct:.1}%")),
                        )),
                )),
        )
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 4. KeyValueList
// ─────────────────────────────────────────────────────────────────────────────

/// A key-value metadata row inside [`KeyValueList`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyValueRow {
    pub key: String,
    pub value: String,
    pub monospace: bool,
}

impl KeyValueRow {
    #[must_use]
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            monospace: false,
        }
    }

    #[must_use]
    pub fn monospace(mut self, mono: bool) -> Self {
        self.monospace = mono;
        self
    }
}

/// Definition-list inspector for configuration, billing details, and entity properties.
#[derive(Debug, Clone, Default)]
pub struct KeyValueList {
    rows: Vec<KeyValueRow>,
    class: String,
}

#[must_use]
pub fn key_value_list() -> KeyValueList {
    KeyValueList::default()
}

impl KeyValueList {
    #[must_use]
    pub fn row(mut self, row: KeyValueRow) -> Self {
        self.rows.push(row);
        self
    }

    #[must_use]
    pub fn rows(mut self, rows: impl IntoIterator<Item = KeyValueRow>) -> Self {
        self.rows.extend(rows);
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for KeyValueList {
    fn render(&self) -> Node {
        let mut dl = Element::new("dl").attr(
            "class",
            merge_classes(&[
                "yav-kv-list divide-y divide-slate-200 dark:divide-slate-800 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900",
                &self.class,
            ]),
        );

        for row in &self.rows {
            let val_cls = if row.monospace {
                "text-sm font-mono text-slate-900 dark:text-slate-100"
            } else {
                "text-sm text-slate-900 dark:text-slate-100"
            };
            dl = dl.child(Node::Element(
                Element::new("div")
                    .attr(
                        "class",
                        "flex flex-col sm:flex-row sm:items-center sm:justify-between gap-1 px-4 py-3",
                    )
                    .child(Node::Element(
                        Element::new("dt")
                            .attr("class", "text-xs font-medium text-slate-500 dark:text-slate-400")
                            .child(Node::Text(row.key.clone())),
                    ))
                    .child(Node::Element(
                        Element::new("dd")
                            .attr("class", val_cls)
                            .child(Node::Text(row.value.clone())),
                    )),
            ));
        }

        Node::Element(dl)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 5. CopyField
// ─────────────────────────────────────────────────────────────────────────────

/// Copyable snippet/API-key field wired with declarative `yav:copy`.
#[derive(Debug, Clone)]
pub struct CopyField {
    label: Option<String>,
    value: String,
    masked: bool,
    class: String,
}

#[must_use]
pub fn copy_field(value: impl Into<String>) -> CopyField {
    CopyField {
        label: None,
        value: value.into(),
        masked: false,
        class: String::new(),
    }
}

impl CopyField {
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for CopyField {
    fn render(&self) -> Node {
        let display = if self.masked && self.value.len() > 8 {
            let prefix: String = self.value.chars().take(6).collect();
            let suffix: String = self
                .value
                .chars()
                .rev()
                .take(4)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            format!("{prefix}••••••••{suffix}")
        } else {
            self.value.clone()
        };

        let mut wrap = Element::new("div").attr(
            "class",
            merge_classes(&["yav-copy-field space-y-1", &self.class]),
        );
        if let Some(ref lbl) = self.label {
            wrap = wrap.child(Node::Element(
                Element::new("span")
                    .attr(
                        "class",
                        "block text-xs font-medium text-slate-600 dark:text-slate-300",
                    )
                    .child(Node::Text(lbl.clone())),
            ));
        }

        wrap = wrap.child(Node::Element(
            Element::new("div")
                .attr(
                    "class",
                    "flex items-center justify-between gap-2 rounded-lg border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-950 px-3 py-2",
                )
                .child(Node::Element(
                    Element::new("code")
                        .attr("class", "text-xs font-mono text-slate-800 dark:text-slate-200 truncate")
                        .child(Node::Text(display)),
                ))
                .child(Node::Element(
                    Element::new("button")
                        .attr("type", "button")
                        .attr("yav:copy", &self.value)
                        .attr(
                            "class",
                            "shrink-0 rounded bg-indigo-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-indigo-500",
                        )
                        .child(Node::text("Copy")),
                )),
        ));

        Node::Element(wrap)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 6. TagInput
// ─────────────────────────────────────────────────────────────────────────────

/// Multi-tag pill input for labels, scopes, or permissions.
#[derive(Debug, Clone)]
pub struct TagInput {
    name: String,
    label: Option<String>,
    tags: Vec<String>,
    placeholder: String,
    class: String,
}

#[must_use]
pub fn tag_input(name: impl Into<String>) -> TagInput {
    TagInput {
        name: name.into(),
        label: None,
        tags: Vec::new(),
        placeholder: "Add tags (comma separated)...".to_string(),
        class: String::new(),
    }
}

impl TagInput {
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn tags(mut self, tags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for TagInput {
    fn render(&self) -> Node {
        let mut wrap = Element::new("div").attr(
            "class",
            merge_classes(&["yav-tag-input space-y-1.5", &self.class]),
        );
        if let Some(ref lbl) = self.label {
            wrap = wrap.child(Node::Element(
                Element::new("label")
                    .attr("for", &self.name)
                    .attr(
                        "class",
                        "block text-sm font-medium text-slate-700 dark:text-slate-200",
                    )
                    .child(Node::Text(lbl.clone())),
            ));
        }

        let mut pills = Element::new("div").attr("class", "flex flex-wrap gap-1.5 mb-2");
        for tag in &self.tags {
            pills = pills.child(Node::Element(
                Element::new("span")
                    .attr(
                        "class",
                        "inline-flex items-center gap-1 rounded-md bg-indigo-50 dark:bg-indigo-950/60 px-2 py-0.5 text-xs font-medium text-indigo-700 dark:text-indigo-300 border border-indigo-200 dark:border-indigo-800",
                    )
                    .child(Node::Text(tag.clone())),
            ));
        }

        wrap = wrap.child(Node::Element(pills)).child(Node::Element(
            Element::new("input")
                .attr("type", "text")
                .attr("id", &self.name)
                .attr("name", &self.name)
                .attr("value", self.tags.join(", "))
                .attr("placeholder", &self.placeholder)
                .attr(
                    "class",
                    "w-full rounded-lg border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-2 text-sm text-slate-900 dark:text-slate-100",
                ),
        ));

        Node::Element(wrap)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 7. ColorPicker
// ─────────────────────────────────────────────────────────────────────────────

/// Brand/theme color selector with quick swatches and native color input.
#[derive(Debug, Clone)]
pub struct ColorPicker {
    name: String,
    label: Option<String>,
    value: String,
    presets: Vec<String>,
    class: String,
}

#[must_use]
pub fn color_picker(name: impl Into<String>, value: impl Into<String>) -> ColorPicker {
    ColorPicker {
        name: name.into(),
        label: None,
        value: value.into(),
        presets: vec![
            "#4f46e5".into(),
            "#0ea5e9".into(),
            "#10b981".into(),
            "#f59e0b".into(),
            "#f43f5e".into(),
        ],
        class: String::new(),
    }
}

impl ColorPicker {
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn presets(mut self, presets: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.presets = presets.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for ColorPicker {
    fn render(&self) -> Node {
        let mut wrap = Element::new("div").attr(
            "class",
            merge_classes(&["yav-color-picker space-y-2", &self.class]),
        );
        if let Some(ref lbl) = self.label {
            wrap = wrap.child(Node::Element(
                Element::new("label")
                    .attr("for", &self.name)
                    .attr(
                        "class",
                        "block text-sm font-medium text-slate-700 dark:text-slate-200",
                    )
                    .child(Node::Text(lbl.clone())),
            ));
        }

        let mut row = Element::new("div").attr("class", "flex items-center gap-2");
        row = row.child(Node::Element(
            Element::new("input")
                .attr("type", "color")
                .attr("id", &self.name)
                .attr("name", &self.name)
                .attr("value", &self.value)
                .attr("class", "h-9 w-12 cursor-pointer rounded border border-slate-300 dark:border-slate-700 bg-transparent p-0.5"),
        ));
        for hex in &self.presets {
            row = row.child(Node::Element(
                Element::new("span")
                    .attr("title", hex)
                    .attr("data-color-swatch", hex)
                    .attr(
                        "class",
                        "h-6 w-6 rounded-full border border-slate-300 dark:border-slate-700",
                    )
                    .attr("style", format!("background-color: {hex}")),
            ));
        }
        row = row.child(Node::Element(
            Element::new("code")
                .attr(
                    "class",
                    "ml-1 text-xs font-mono text-slate-500 dark:text-slate-400",
                )
                .child(Node::Text(self.value.clone())),
        ));

        Node::Element(wrap.child(Node::Element(row)))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 8. AnnouncementBanner
// ─────────────────────────────────────────────────────────────────────────────

/// Visual tone for [`AnnouncementBanner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BannerTone {
    #[default]
    Info,
    Success,
    Warning,
}

/// Top-level system announcement or release banner, dismissible with `data-dismiss`.
#[derive(Debug, Clone)]
pub struct AnnouncementBanner {
    id: String,
    message: String,
    cta: Option<(String, String)>,
    tone: BannerTone,
    dismissible: bool,
    class: String,
}

#[must_use]
pub fn announcement_banner(
    id: impl Into<String>,
    message: impl Into<String>,
) -> AnnouncementBanner {
    AnnouncementBanner {
        id: id.into(),
        message: message.into(),
        cta: None,
        tone: BannerTone::Info,
        dismissible: true,
        class: String::new(),
    }
}

impl AnnouncementBanner {
    #[must_use]
    pub fn cta(mut self, label: impl Into<String>, href: impl Into<String>) -> Self {
        self.cta = Some((label.into(), href.into()));
        self
    }

    #[must_use]
    pub fn tone(mut self, tone: BannerTone) -> Self {
        self.tone = tone;
        self
    }

    #[must_use]
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for AnnouncementBanner {
    fn render(&self) -> Node {
        let tone_cls = match self.tone {
            BannerTone::Info => "bg-indigo-600 text-white",
            BannerTone::Success => "bg-emerald-600 text-white",
            BannerTone::Warning => "bg-amber-500 text-slate-950",
        };
        let mut bar = Element::new("div")
            .attr("id", &self.id)
            .attr("role", "region")
            .attr("aria-label", "Announcement")
            .attr(
                "class",
                merge_classes(&[
                    "yav-announcement-banner flex items-center justify-between gap-4 px-4 py-2.5 text-sm font-medium rounded-lg",
                    tone_cls,
                    &self.class,
                ]),
            );

        let mut content = Element::new("div")
            .attr("class", "flex flex-wrap items-center gap-3")
            .child(Node::Element(
                Element::new("span").child(Node::Text(self.message.clone())),
            ));
        if let Some((ref label, ref href)) = self.cta {
            content = content.child(Node::Element(
                Element::new("a")
                    .attr("href", escape_url(href).unwrap_or_else(|| "#".to_string()))
                    .attr("class", "underline font-semibold")
                    .child(Node::Text(label.clone())),
            ));
        }

        bar = bar.child(Node::Element(content));
        if self.dismissible {
            bar = bar.child(Node::Element(
                Element::new("button")
                    .attr("type", "button")
                    .attr("data-dismiss", format!("#{}", self.id))
                    .attr("aria-label", "Dismiss announcement")
                    .attr(
                        "class",
                        "rounded px-2 py-0.5 text-xs opacity-80 hover:opacity-100",
                    )
                    .child(Node::text("×")),
            ));
        }

        Node::Element(bar)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 9. NotificationCenter
// ─────────────────────────────────────────────────────────────────────────────

/// An individual notification item inside [`NotificationCenter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationItem {
    pub title: String,
    pub body: String,
    pub time: String,
    pub unread: bool,
}

impl NotificationItem {
    #[must_use]
    pub fn new(title: impl Into<String>, body: impl Into<String>, time: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            time: time.into(),
            unread: true,
        }
    }

    #[must_use]
    pub fn unread(mut self, unread: bool) -> Self {
        self.unread = unread;
        self
    }
}

/// Interactive notification bell + unread counter + toggleable popover drawer.
#[derive(Debug, Clone)]
pub struct NotificationCenter {
    id: String,
    items: Vec<NotificationItem>,
    class: String,
}

#[must_use]
pub fn notification_center(id: impl Into<String>) -> NotificationCenter {
    NotificationCenter {
        id: id.into(),
        items: Vec::new(),
        class: String::new(),
    }
}

impl NotificationCenter {
    #[must_use]
    pub fn item(mut self, item: NotificationItem) -> Self {
        self.items.push(item);
        self
    }

    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = NotificationItem>) -> Self {
        self.items.extend(items);
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for NotificationCenter {
    fn render(&self) -> Node {
        let unread_count = self.items.iter().filter(|n| n.unread).count();
        let panel_id = format!("{}-panel", self.id);

        let mut btn = Element::new("button")
            .attr("type", "button")
            .attr("yav:toggle", format!("#{panel_id}"))
            .attr("aria-label", "Notifications")
            .attr(
                "class",
                "relative inline-flex items-center gap-1.5 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-1.5 text-xs font-medium text-slate-700 dark:text-slate-200",
            )
            .child(Node::text("Inbox"));

        if unread_count > 0 {
            btn = btn.child(Node::Element(
                Element::new("span")
                    .attr(
                        "class",
                        "inline-flex h-4 min-w-[16px] items-center justify-center rounded-full bg-rose-600 px-1 text-[10px] font-bold text-white",
                    )
                    .child(Node::Text(unread_count.to_string())),
            ));
        }

        let mut panel = Element::new("div")
            .attr("id", &panel_id)
            .attr("hidden", "true")
            .attr("yav:click-outside", "close")
            .attr(
                "class",
                "hidden absolute right-0 mt-2 w-80 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3 shadow-xl z-50 space-y-2",
            );

        for item in &self.items {
            panel = panel.child(Node::Element(
                Element::new("div")
                    .attr(
                        "class",
                        "rounded-lg border border-slate-100 dark:border-slate-800 p-2.5 text-xs",
                    )
                    .child(Node::Element(
                        Element::new("div")
                            .attr("class", "flex items-center justify-between font-semibold")
                            .child(Node::Text(item.title.clone()))
                            .child(Node::Element(
                                Element::new("span")
                                    .attr("class", "text-[11px] font-normal text-slate-400")
                                    .child(Node::Text(item.time.clone())),
                            )),
                    ))
                    .child(Node::Element(
                        Element::new("p")
                            .attr("class", "mt-1 text-slate-600 dark:text-slate-400")
                            .child(Node::Text(item.body.clone())),
                    )),
            ));
        }

        Node::Element(
            Element::new("div")
                .attr("id", &self.id)
                .attr(
                    "class",
                    merge_classes(&["yav-notification-center relative inline-block", &self.class]),
                )
                .child(Node::Element(btn))
                .child(Node::Element(panel)),
        )
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 10. ActivityFeed
// ─────────────────────────────────────────────────────────────────────────────

/// A collaborative activity entry inside [`ActivityFeed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEvent {
    pub actor: String,
    pub verb: String,
    pub target: String,
    pub time: String,
}

impl ActivityEvent {
    #[must_use]
    pub fn new(
        actor: impl Into<String>,
        verb: impl Into<String>,
        target: impl Into<String>,
        time: impl Into<String>,
    ) -> Self {
        Self {
            actor: actor.into(),
            verb: verb.into(),
            target: target.into(),
            time: time.into(),
        }
    }
}

/// Chronological workspace activity stream with actor initials and timestamps.
#[derive(Debug, Clone, Default)]
pub struct ActivityFeed {
    events: Vec<ActivityEvent>,
    class: String,
}

#[must_use]
pub fn activity_feed() -> ActivityFeed {
    ActivityFeed::default()
}

impl ActivityFeed {
    #[must_use]
    pub fn event(mut self, ev: ActivityEvent) -> Self {
        self.events.push(ev);
        self
    }

    #[must_use]
    pub fn events(mut self, events: impl IntoIterator<Item = ActivityEvent>) -> Self {
        self.events.extend(events);
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for ActivityFeed {
    fn render(&self) -> Node {
        let mut ul = Element::new("ul").attr(
            "class",
            merge_classes(&["yav-activity-feed space-y-3", &self.class]),
        );

        for ev in &self.events {
            let initial = ev
                .actor
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "?".to_string());
            ul = ul.child(Node::Element(
                Element::new("li")
                    .attr(
                        "class",
                        "flex items-start gap-3 rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3 text-sm",
                    )
                    .child(Node::Element(
                        Element::new("span")
                            .attr(
                                "class",
                                "inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-indigo-100 dark:bg-indigo-950 text-xs font-bold text-indigo-700 dark:text-indigo-300",
                            )
                            .child(Node::Text(initial)),
                    ))
                    .child(Node::Element(
                        Element::new("div")
                            .attr("class", "flex-1 min-w-0")
                            .child(Node::Element(
                                Element::new("p")
                                    .attr("class", "text-slate-700 dark:text-slate-200")
                                    .child(Node::Element(
                                        Element::new("strong").child(Node::Text(ev.actor.clone())),
                                    ))
                                    .child(Node::Text(format!(" {} ", ev.verb)))
                                    .child(Node::Element(
                                        Element::new("span")
                                            .attr("class", "font-medium text-indigo-600 dark:text-indigo-400")
                                            .child(Node::Text(ev.target.clone())),
                                    )),
                            ))
                            .child(Node::Element(
                                Element::new("time")
                                    .attr("class", "text-xs text-slate-400")
                                    .child(Node::Text(ev.time.clone())),
                            )),
                    )),
            ));
        }

        Node::Element(ul)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 11. PricingTable
// ─────────────────────────────────────────────────────────────────────────────

/// A subscription tier plan inside [`PricingTable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PricingPlan {
    pub name: String,
    pub price_monthly: String,
    pub price_yearly: String,
    pub description: String,
    pub features: Vec<String>,
    pub cta_label: String,
    pub cta_href: String,
    pub highlighted: bool,
}

impl PricingPlan {
    #[must_use]
    pub fn new(name: impl Into<String>, price_monthly: impl Into<String>) -> Self {
        let m = price_monthly.into();
        Self {
            name: name.into(),
            price_yearly: m.clone(),
            price_monthly: m,
            description: String::new(),
            features: Vec::new(),
            cta_label: "Select Plan".to_string(),
            cta_href: "/login".to_string(),
            highlighted: false,
        }
    }

    #[must_use]
    pub fn price_yearly(mut self, price: impl Into<String>) -> Self {
        self.price_yearly = price.into();
        self
    }

    #[must_use]
    pub fn description(mut self, desc: impl Into<String>) -> Self {
        self.description = desc.into();
        self
    }

    #[must_use]
    pub fn features(mut self, features: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.features.extend(features.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub fn cta(mut self, label: impl Into<String>, href: impl Into<String>) -> Self {
        self.cta_label = label.into();
        self.cta_href = href.into();
        self
    }

    #[must_use]
    pub fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }
}

/// Multi-tier SaaS pricing comparison table.
///
/// Renders strictly **0 B JS** by default (`interactive(false)`), or can opt
/// into a live Monthly/Annual toggle (`interactive(true)` using `yav:state`).
#[derive(Debug, Clone, Default)]
pub struct PricingTable {
    plans: Vec<PricingPlan>,
    interactive: bool,
    class: String,
}

#[must_use]
pub fn pricing_table() -> PricingTable {
    PricingTable::default()
}

impl PricingTable {
    #[must_use]
    pub fn plan(mut self, plan: PricingPlan) -> Self {
        self.plans.push(plan);
        self
    }

    #[must_use]
    pub fn plans(mut self, plans: impl IntoIterator<Item = PricingPlan>) -> Self {
        self.plans.extend(plans);
        self
    }

    #[must_use]
    pub fn interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for PricingTable {
    fn render(&self) -> Node {
        let mut root = Element::new("section").attr(
            "class",
            merge_classes(&["yav-pricing-table space-y-6", &self.class]),
        );

        if self.interactive {
            root = root.attr("yav:state", "annual:false").child(Node::Element(
                Element::new("div")
                    .attr("class", "flex items-center justify-center gap-3")
                    .child(Node::Element(
                        Element::new("button")
                            .attr("type", "button")
                            .attr("yav:on-click", "annual=false")
                            .attr(
                                "class",
                                "rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-1.5 text-xs font-medium",
                            )
                            .child(Node::text("Monthly")),
                    ))
                    .child(Node::Element(
                        Element::new("button")
                            .attr("type", "button")
                            .attr("yav:on-click", "annual=true")
                            .attr(
                                "class",
                                "rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white",
                            )
                            .child(Node::text("Annual (Save 20%)")),
                    )),
            ));
        }

        let mut grid = Element::new("div").attr("class", "grid grid-cols-1 md:grid-cols-3 gap-6");
        for plan in &self.plans {
            let border = if plan.highlighted {
                "border-indigo-500 ring-2 ring-indigo-500/20"
            } else {
                "border-slate-200 dark:border-slate-800"
            };
            let mut feat_list = Element::new("ul").attr("class", "mt-4 space-y-2 text-sm flex-1");
            for f in &plan.features {
                feat_list = feat_list.child(Node::Element(
                    Element::new("li")
                        .attr(
                            "class",
                            "flex items-center gap-2 text-slate-600 dark:text-slate-300",
                        )
                        .child(Node::Text(format!("✓ {f}"))),
                ));
            }

            let mut price_el = Element::new("p").attr("class", "mt-3 text-3xl font-bold");
            if self.interactive {
                price_el = price_el
                    .attr(
                        "yav:text",
                        format!(
                            "annual ? '{}' : '{}'",
                            plan.price_yearly, plan.price_monthly
                        ),
                    )
                    .child(Node::Text(plan.price_monthly.clone()));
            } else {
                price_el = price_el.child(Node::Text(plan.price_monthly.clone()));
            }

            grid = grid.child(Node::Element(
                Element::new("div")
                    .attr(
                        "class",
                        format!("flex flex-col rounded-2xl border {border} bg-white dark:bg-slate-900 p-6"),
                    )
                    .child(Node::Element(
                        Element::new("h3")
                            .attr("class", "text-lg font-semibold")
                            .child(Node::Text(plan.name.clone())),
                    ))
                    .child(Node::Element(
                        Element::new("p")
                            .attr("class", "mt-1 text-xs text-slate-500")
                            .child(Node::Text(plan.description.clone())),
                    ))
                    .child(Node::Element(price_el))
                    .child(Node::Element(feat_list))
                    .child(Node::Element(
                        Element::new("a")
                            .attr("href", escape_url(&plan.cta_href).unwrap_or_else(|| "#".to_string()))
                            .attr(
                                "class",
                                if plan.highlighted {
                                    "mt-6 inline-flex justify-center rounded-lg bg-indigo-600 px-4 py-2 text-sm font-medium text-white hover:bg-indigo-500"
                                } else {
                                    "mt-6 inline-flex justify-center rounded-lg border border-slate-300 dark:border-slate-700 px-4 py-2 text-sm font-medium hover:bg-slate-50 dark:hover:bg-slate-800"
                                },
                            )
                            .child(Node::Text(plan.cta_label.clone())),
                    )),
            ));
        }

        Node::Element(root.child(Node::Element(grid)))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 12. TreeView
// ─────────────────────────────────────────────────────────────────────────────

/// Hierarchical node inside [`TreeView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    pub label: String,
    pub badge: Option<String>,
    pub children: Vec<TreeNode>,
    pub open: bool,
}

impl TreeNode {
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            badge: None,
            children: Vec::new(),
            open: true,
        }
    }

    #[must_use]
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    #[must_use]
    pub fn child(mut self, child: TreeNode) -> Self {
        self.children.push(child);
        self
    }

    #[must_use]
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
}

fn render_tree_node(node: &TreeNode) -> Node {
    if node.children.is_empty() {
        let mut li = Element::new("li").attr(
            "class",
            "flex items-center justify-between py-1 px-2 text-sm text-slate-700 dark:text-slate-300",
        );
        li = li.child(Node::Text(node.label.clone()));
        if let Some(ref b) = node.badge {
            li = li.child(Node::Element(
                Element::new("span")
                    .attr(
                        "class",
                        "rounded bg-slate-100 dark:bg-slate-800 px-1.5 py-0.5 text-[11px] font-mono text-slate-500",
                    )
                    .child(Node::Text(b.clone())),
            ));
        }
        return Node::Element(li);
    }

    let mut details = Element::new("details").attr("class", "pl-3");
    if node.open {
        details = details.bool_attr("open", true);
    }
    let mut summary = Element::new("summary")
        .attr("class", "cursor-pointer select-none py-1 text-sm font-medium text-slate-900 dark:text-slate-100")
        .child(Node::Text(node.label.clone()));
    if let Some(ref b) = node.badge {
        summary = summary.child(Node::Element(
            Element::new("span")
                .attr("class", "ml-2 rounded bg-indigo-50 dark:bg-indigo-950 px-1.5 py-0.5 text-[11px] text-indigo-600 dark:text-indigo-300")
                .child(Node::Text(b.clone())),
        ));
    }

    let mut sub = Element::new("ul").attr(
        "class",
        "ml-2 border-l border-slate-200 dark:border-slate-800 pl-2",
    );
    for ch in &node.children {
        sub = sub.child(render_tree_node(ch));
    }

    Node::Element(
        Element::new("li").child(Node::Element(
            details
                .child(Node::Element(summary))
                .child(Node::Element(sub)),
        )),
    )
}

/// Zero-JS accessible collapsible tree explorer built on native `<details>/<summary>`.
#[derive(Debug, Clone, Default)]
pub struct TreeView {
    nodes: Vec<TreeNode>,
    class: String,
}

#[must_use]
pub fn tree_view() -> TreeView {
    TreeView::default()
}

impl TreeView {
    #[must_use]
    pub fn node(mut self, node: TreeNode) -> Self {
        self.nodes.push(node);
        self
    }

    #[must_use]
    pub fn nodes(mut self, nodes: impl IntoIterator<Item = TreeNode>) -> Self {
        self.nodes.extend(nodes);
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for TreeView {
    fn render(&self) -> Node {
        let mut ul = Element::new("ul")
            .attr("role", "tree")
            .attr(
                "class",
                merge_classes(&[
                    "yav-tree-view rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-3 space-y-1",
                    &self.class,
                ]),
            );
        for n in &self.nodes {
            ul = ul.child(render_tree_node(n));
        }
        Node::Element(ul)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 13. SplitButton
// ─────────────────────────────────────────────────────────────────────────────

/// Secondary menu item inside [`SplitButton`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitAction {
    pub label: String,
    pub href: String,
}

impl SplitAction {
    #[must_use]
    pub fn new(label: impl Into<String>, href: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            href: href.into(),
        }
    }
}

/// Primary CTA paired with a toggleable dropdown list of secondary actions.
#[derive(Debug, Clone)]
pub struct SplitButton {
    id: String,
    primary_label: String,
    primary_href: String,
    actions: Vec<SplitAction>,
    class: String,
}

#[must_use]
pub fn split_button(
    id: impl Into<String>,
    primary_label: impl Into<String>,
    primary_href: impl Into<String>,
) -> SplitButton {
    SplitButton {
        id: id.into(),
        primary_label: primary_label.into(),
        primary_href: primary_href.into(),
        actions: Vec::new(),
        class: String::new(),
    }
}

impl SplitButton {
    #[must_use]
    pub fn action(mut self, action: SplitAction) -> Self {
        self.actions.push(action);
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for SplitButton {
    fn render(&self) -> Node {
        let menu_id = format!("{}-menu", self.id);
        let mut menu = Element::new("div")
            .attr("id", &menu_id)
            .attr("role", "menu")
            .attr("hidden", "true")
            .attr("yav:click-outside", "close")
            .attr(
                "class",
                "hidden absolute right-0 mt-1 w-48 rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-1 shadow-lg z-40",
            );

        for act in &self.actions {
            menu = menu.child(Node::Element(
                Element::new("a")
                    .attr("href", escape_url(&act.href).unwrap_or_else(|| "#".to_string()))
                    .attr("role", "menuitem")
                    .attr(
                        "class",
                        "block rounded-md px-3 py-1.5 text-xs text-slate-700 dark:text-slate-200 hover:bg-slate-100 dark:hover:bg-slate-800",
                    )
                    .child(Node::Text(act.label.clone())),
            ));
        }

        Node::Element(
            Element::new("div")
                .attr("id", &self.id)
                .attr(
                    "class",
                    merge_classes(&["yav-split-button relative inline-flex", &self.class]),
                )
                .child(Node::Element(
                    Element::new("a")
                        .attr("href", escape_url(&self.primary_href).unwrap_or_else(|| "#".to_string()))
                        .attr(
                            "class",
                            "rounded-l-lg bg-indigo-600 px-3.5 py-2 text-xs font-semibold text-white hover:bg-indigo-500",
                        )
                        .child(Node::Text(self.primary_label.clone())),
                ))
                .child(Node::Element(
                    Element::new("button")
                        .attr("type", "button")
                        .attr("yav:toggle", format!("#{menu_id}"))
                        .attr("aria-haspopup", "menu")
                        .attr(
                            "class",
                            "rounded-r-lg border-l border-indigo-500 bg-indigo-600 px-2 py-2 text-xs text-white hover:bg-indigo-500",
                        )
                        .child(Node::text("▾")),
                ))
                .child(Node::Element(menu)),
        )
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 14. Countdown
// ─────────────────────────────────────────────────────────────────────────────

/// Semantic sprint/launch countdown timer display.
#[derive(Debug, Clone)]
pub struct Countdown {
    days: u32,
    hours: u32,
    minutes: u32,
    seconds: u32,
    label: Option<String>,
    class: String,
}

#[must_use]
pub fn countdown(days: u32, hours: u32, minutes: u32, seconds: u32) -> Countdown {
    Countdown {
        days,
        hours,
        minutes,
        seconds,
        label: None,
        class: String::new(),
    }
}

impl Countdown {
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn class(mut self, cls: impl Into<String>) -> Self {
        self.class = cls.into();
        self
    }
}

impl Component for Countdown {
    fn render(&self) -> Node {
        let mut wrap = Element::new("div").attr(
            "class",
            merge_classes(&["yav-countdown inline-flex flex-col gap-1.5", &self.class]),
        );
        if let Some(ref lbl) = self.label {
            wrap = wrap.child(Node::Element(
                Element::new("span")
                    .attr(
                        "class",
                        "text-xs font-medium text-slate-500 dark:text-slate-400",
                    )
                    .child(Node::Text(lbl.clone())),
            ));
        }

        let mut units = Element::new("div").attr("class", "flex items-center gap-2");
        for (val, unit) in [
            (self.days, "d"),
            (self.hours, "h"),
            (self.minutes, "m"),
            (self.seconds, "s"),
        ] {
            units = units.child(Node::Element(
                Element::new("div")
                    .attr(
                        "class",
                        "rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 px-2.5 py-1.5 text-center",
                    )
                    .child(Node::Element(
                        Element::new("span")
                            .attr("class", "font-mono text-sm font-bold text-slate-900 dark:text-white")
                            .child(Node::Text(format!("{val:02}{unit}"))),
                    )),
            ));
        }

        Node::Element(wrap.child(Node::Element(units)))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Declarative rsx! JSX Component Adapters (*Props + PascalCase constructors)
// ─────────────────────────────────────────────────────────────────────────────

/// Properties for [`AvatarGroup`] when used as `<AvatarGroup ... />` in `rsx!`.
#[derive(Debug, Clone, PartialEq)]
pub struct AvatarGroupProps {
    pub items: Vec<AvatarGroupItem>,
    pub max_visible: usize,
    pub class: String,
}

impl Default for AvatarGroupProps {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            max_visible: 4,
            class: String::new(),
        }
    }
}

/// Functional `rsx!` adapter for [`AvatarGroup`].
#[allow(non_snake_case)]
pub fn AvatarGroup(props: AvatarGroupProps) -> Node {
    avatar_group()
        .items(props.items)
        .max_visible(props.max_visible)
        .class(props.class)
        .render()
}

/// Properties for [`StatusDot`] when used as `<StatusDot ... />` in `rsx!`.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusDotProps {
    pub state: ServiceState,
    pub label: Option<String>,
    pub pulse: bool,
    pub class: String,
}

impl Default for StatusDotProps {
    fn default() -> Self {
        Self {
            state: ServiceState::Operational,
            label: None,
            pulse: true,
            class: String::new(),
        }
    }
}

/// Functional `rsx!` adapter for [`StatusDot`].
#[allow(non_snake_case)]
pub fn StatusDot(props: StatusDotProps) -> Node {
    let mut comp = status_dot(props.state)
        .pulse(props.pulse)
        .class(props.class);
    if let Some(label) = props.label {
        comp = comp.label(label);
    }
    comp.render()
}

/// Properties for [`QuotaBar`] when used as `<QuotaBar ... />` in `rsx!`.
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaBarProps {
    pub label: String,
    pub used: u64,
    pub limit: u64,
    pub unit: String,
    pub class: String,
}

impl Default for QuotaBarProps {
    fn default() -> Self {
        Self {
            label: String::new(),
            used: 0,
            limit: 100,
            unit: String::new(),
            class: String::new(),
        }
    }
}

/// Functional `rsx!` adapter for [`QuotaBar`].
#[allow(non_snake_case)]
pub fn QuotaBar(props: QuotaBarProps) -> Node {
    quota_bar(props.label, props.used, props.limit)
        .unit(props.unit)
        .class(props.class)
        .render()
}

/// Properties for [`KeyValueList`] when used as `<KeyValueList ... />` in `rsx!`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyValueListProps {
    pub rows: Vec<KeyValueRow>,
    pub class: String,
}

/// Functional `rsx!` adapter for [`KeyValueList`].
#[allow(non_snake_case)]
pub fn KeyValueList(props: KeyValueListProps) -> Node {
    key_value_list()
        .rows(props.rows)
        .class(props.class)
        .render()
}

/// Properties for [`CopyField`] when used as `<CopyField ... />` in `rsx!`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyFieldProps {
    pub label: Option<String>,
    pub value: String,
    pub masked: bool,
    pub class: String,
}

/// Functional `rsx!` adapter for [`CopyField`].
#[allow(non_snake_case)]
pub fn CopyField(props: CopyFieldProps) -> Node {
    let mut comp = copy_field(props.value)
        .masked(props.masked)
        .class(props.class);
    if let Some(label) = props.label {
        comp = comp.label(label);
    }
    comp.render()
}

/// Properties for [`TagInput`] when used as `<TagInput ... />` in `rsx!`.
#[derive(Debug, Clone, PartialEq)]
pub struct TagInputProps {
    pub name: String,
    pub label: Option<String>,
    pub tags: Vec<String>,
    pub placeholder: String,
    pub class: String,
}

impl Default for TagInputProps {
    fn default() -> Self {
        Self {
            name: String::new(),
            label: None,
            tags: Vec::new(),
            placeholder: "Add tags (comma separated)...".to_string(),
            class: String::new(),
        }
    }
}

/// Functional `rsx!` adapter for [`TagInput`].
#[allow(non_snake_case)]
pub fn TagInput(props: TagInputProps) -> Node {
    let mut comp = tag_input(props.name)
        .tags(props.tags)
        .placeholder(props.placeholder)
        .class(props.class);
    if let Some(label) = props.label {
        comp = comp.label(label);
    }
    comp.render()
}

/// Properties for [`ColorPicker`] when used as `<ColorPicker ... />` in `rsx!`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorPickerProps {
    pub name: String,
    pub label: Option<String>,
    pub value: String,
    pub presets: Vec<String>,
    pub class: String,
}

impl Default for ColorPickerProps {
    fn default() -> Self {
        Self {
            name: String::new(),
            label: None,
            value: "#4f46e5".to_string(),
            presets: Vec::new(),
            class: String::new(),
        }
    }
}

/// Functional `rsx!` adapter for [`ColorPicker`].
#[allow(non_snake_case)]
pub fn ColorPicker(props: ColorPickerProps) -> Node {
    let mut comp = color_picker(props.name, props.value).class(props.class);
    if let Some(label) = props.label {
        comp = comp.label(label);
    }
    if !props.presets.is_empty() {
        comp = comp.presets(props.presets);
    }
    comp.render()
}

/// Properties for [`AnnouncementBanner`] when used as `<AnnouncementBanner ... />` in `rsx!`.
#[derive(Debug, Clone, PartialEq)]
pub struct AnnouncementBannerProps {
    pub id: String,
    pub message: String,
    pub cta_label: Option<String>,
    pub cta_href: Option<String>,
    pub tone: BannerTone,
    pub dismissible: bool,
    pub class: String,
}

impl Default for AnnouncementBannerProps {
    fn default() -> Self {
        Self {
            id: String::new(),
            message: String::new(),
            cta_label: None,
            cta_href: None,
            tone: BannerTone::Info,
            dismissible: true,
            class: String::new(),
        }
    }
}

/// Functional `rsx!` adapter for [`AnnouncementBanner`].
#[allow(non_snake_case)]
pub fn AnnouncementBanner(props: AnnouncementBannerProps) -> Node {
    let mut comp = announcement_banner(props.id, props.message)
        .tone(props.tone)
        .dismissible(props.dismissible)
        .class(props.class);
    if let (Some(label), Some(href)) = (props.cta_label, props.cta_href) {
        comp = comp.cta(label, href);
    }
    comp.render()
}

/// Properties for [`NotificationCenter`] when used as `<NotificationCenter ... />` in `rsx!`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotificationCenterProps {
    pub id: String,
    pub items: Vec<NotificationItem>,
    pub class: String,
}

/// Functional `rsx!` adapter for [`NotificationCenter`].
#[allow(non_snake_case)]
pub fn NotificationCenter(props: NotificationCenterProps) -> Node {
    notification_center(props.id)
        .items(props.items)
        .class(props.class)
        .render()
}

/// Properties for [`ActivityFeed`] when used as `<ActivityFeed ... />` in `rsx!`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActivityFeedProps {
    pub events: Vec<ActivityEvent>,
    pub class: String,
}

/// Functional `rsx!` adapter for [`ActivityFeed`].
#[allow(non_snake_case)]
pub fn ActivityFeed(props: ActivityFeedProps) -> Node {
    activity_feed()
        .events(props.events)
        .class(props.class)
        .render()
}

/// Properties for [`PricingTable`] when used as `<PricingTable ... />` in `rsx!`.
#[derive(Debug, Clone, PartialEq)]
pub struct PricingTableProps {
    pub plans: Vec<PricingPlan>,
    pub interactive: bool,
    pub class: String,
}

impl Default for PricingTableProps {
    fn default() -> Self {
        Self {
            plans: Vec::new(),
            interactive: true,
            class: String::new(),
        }
    }
}

/// Functional `rsx!` adapter for [`PricingTable`].
#[allow(non_snake_case)]
pub fn PricingTable(props: PricingTableProps) -> Node {
    pricing_table()
        .plans(props.plans)
        .interactive(props.interactive)
        .class(props.class)
        .render()
}

/// Properties for [`TreeView`] when used as `<TreeView ... />` in `rsx!`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeViewProps {
    pub nodes: Vec<TreeNode>,
    pub class: String,
}

/// Functional `rsx!` adapter for [`TreeView`].
#[allow(non_snake_case)]
pub fn TreeView(props: TreeViewProps) -> Node {
    tree_view().nodes(props.nodes).class(props.class).render()
}

/// Properties for [`SplitButton`] when used as `<SplitButton ... />` in `rsx!`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SplitButtonProps {
    pub id: String,
    pub primary_label: String,
    pub primary_href: String,
    pub actions: Vec<SplitAction>,
    pub class: String,
}

/// Functional `rsx!` adapter for [`SplitButton`].
#[allow(non_snake_case)]
pub fn SplitButton(props: SplitButtonProps) -> Node {
    let mut comp =
        split_button(props.id, props.primary_label, props.primary_href).class(props.class);
    for action in props.actions {
        comp = comp.action(action);
    }
    comp.render()
}

/// Properties for [`Countdown`] when used as `<Countdown ... />` in `rsx!`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CountdownProps {
    pub days: u32,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub label: Option<String>,
    pub class: String,
}

/// Functional `rsx!` adapter for [`Countdown`].
#[allow(non_snake_case)]
pub fn Countdown(props: CountdownProps) -> Node {
    let mut comp =
        countdown(props.days, props.hours, props.minutes, props.seconds).class(props.class);
    if let Some(label) = props.label {
        comp = comp.label(label);
    }
    comp.render()
}

// ─────────────────────────────────────────────────────────────────────────────
// 15. CommandPalette (Cmd+K global quick navigation)
// ─────────────────────────────────────────────────────────────────────────────

/// An entry in [`CommandPalette`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPaletteItem {
    pub label: String,
    pub href: String,
    pub shortcut: Option<String>,
}

impl CommandPaletteItem {
    #[must_use]
    pub fn new(label: impl Into<String>, href: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            href: href.into(),
            shortcut: None,
        }
    }

    #[must_use]
    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }
}

/// Global keyboard-triggered command palette (`Ctrl/Cmd+K`) powered by `yav:hotkey` & `yav:filter`.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandPaletteProps {
    pub id: String,
    pub placeholder: String,
    pub items: Vec<CommandPaletteItem>,
    pub class: String,
}

impl Default for CommandPaletteProps {
    fn default() -> Self {
        Self {
            id: "yav-cmdk".to_string(),
            placeholder: "Jump to page or action...".to_string(),
            items: Vec::new(),
            class: String::new(),
        }
    }
}

/// Functional `rsx!` component rendering a `Cmd+K` trigger button and searchable modal palette.
#[allow(non_snake_case)]
pub fn CommandPalette(props: CommandPaletteProps) -> Node {
    let dialog_id = format!("{}-dialog", props.id);
    let item_sel = format!(".{}-item", props.id);

    let trigger = Element::new("button")
        .attr("type", "button")
        .attr("yav:toggle", format!("#{dialog_id}"))
        .attr("yav:hotkey", "ctrl+k")
        .attr(
            "class",
            merge_classes(&[
                "inline-flex items-center gap-2 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-3 py-1.5 text-xs text-slate-500 dark:text-slate-400 hover:border-indigo-400 transition-colors",
                &props.class,
            ]),
        )
        .child(Node::text("Quick search"))
        .child(Node::Element(
            Element::new("kbd")
                .attr(
                    "class",
                    "rounded border border-slate-200 dark:border-slate-700 px-1.5 py-0.5 font-mono text-[10px]",
                )
                .child(Node::text("⌘K")),
        ));

    let mut list = Element::new("div").attr(
        "class",
        "max-h-72 overflow-y-auto divide-y divide-slate-100 dark:divide-slate-800",
    );
    for it in &props.items {
        let mut row = Element::new("a")
            .attr("href", &it.href)
            .attr(
                "class",
                format!(
                    "{}-item flex items-center justify-between px-4 py-2.5 text-sm text-slate-700 dark:text-slate-200 hover:bg-indigo-50 dark:hover:bg-indigo-950/50",
                    props.id
                ),
            )
            .child(Node::Text(it.label.clone()));
        if let Some(ref sc) = it.shortcut {
            row = row.child(Node::Element(
                Element::new("span")
                    .attr("class", "font-mono text-xs text-slate-400")
                    .child(Node::Text(sc.clone())),
            ));
        }
        list = list.child(Node::Element(row));
    }

    let modal = Element::new("div")
        .attr("id", &dialog_id)
        .attr("hidden", "true")
        .attr("role", "dialog")
        .attr("aria-modal", "true")
        .attr("yav:escape", "close")
        .attr("yav:click-outside", "close")
        .attr(
            "class",
            "hidden fixed inset-0 z-50 flex items-start justify-center bg-slate-950/50 backdrop-blur-sm pt-24 px-4",
        )
        .child(Node::Element(
            Element::new("div")
                .attr(
                    "class",
                    "w-full max-w-lg rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 shadow-2xl overflow-hidden",
                )
                .child(Node::Element(
                    Element::new("div")
                        .attr("class", "border-b border-slate-200 dark:border-slate-800 p-3")
                        .child(Node::Element(
                            Element::new("input")
                                .attr("type", "search")
                                .attr("autofocus", "true")
                                .attr("yav:filter", item_sel)
                                .attr("placeholder", &props.placeholder)
                                .attr(
                                    "class",
                                    "w-full bg-transparent text-sm text-slate-900 dark:text-white focus:outline-none",
                                ),
                        )),
                ))
                .child(Node::Element(list)),
        ));

    Node::Fragment(vec![Node::Element(trigger), Node::Element(modal)])
}

// ─────────────────────────────────────────────────────────────────────────────
// 16. FormModal (declarative modal form dialog)
// ─────────────────────────────────────────────────────────────────────────────

/// Props for [`FormModal`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormModalProps {
    pub id: String,
    pub trigger_label: String,
    pub title: String,
    pub action: String,
    pub method: String,
    pub csrf_token: String,
    pub submit_label: String,
    pub class: String,
    pub children: Vec<Node>,
}

/// Functional `rsx!` modal dialog wrapping a CSRF-protected `<form>`.
#[allow(non_snake_case)]
pub fn FormModal(props: FormModalProps) -> Node {
    let modal_id = if props.id.is_empty() {
        "yav-form-modal".to_string()
    } else {
        props.id.clone()
    };
    let method = if props.method.is_empty() {
        "post".to_string()
    } else {
        props.method.clone()
    };
    let submit_label = if props.submit_label.is_empty() {
        "Save".to_string()
    } else {
        props.submit_label.clone()
    };

    let trigger = Element::new("button")
        .attr("type", "button")
        .attr("yav:toggle", format!("#{modal_id}"))
        .attr(
            "class",
            merge_classes(&[
                "inline-flex items-center justify-center rounded-lg bg-indigo-600 px-3.5 py-2 text-xs font-semibold text-white hover:bg-indigo-700 transition-colors",
                &props.class,
            ]),
        )
        .child(Node::Text(props.trigger_label));

    let mut form_el = Element::new("form")
        .attr("method", method)
        .attr("action", props.action)
        .attr("class", "space-y-4");

    if !props.csrf_token.is_empty() {
        form_el = form_el.child(Node::Element(
            Element::new("input")
                .attr("type", "hidden")
                .attr("name", "_csrf")
                .attr("value", props.csrf_token),
        ));
    }
    for ch in props.children {
        form_el = form_el.child(ch);
    }
    form_el = form_el.child(Node::Element(
        Element::new("div")
            .attr("class", "flex justify-end gap-2 pt-2")
            .child(Node::Element(
                Element::new("button")
                    .attr("type", "button")
                    .attr("yav:hide", format!("#{modal_id}"))
                    .attr(
                        "class",
                        "rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-1.5 text-xs font-medium",
                    )
                    .child(Node::text("Cancel")),
            ))
            .child(Node::Element(
                Element::new("button")
                    .attr("type", "submit")
                    .attr(
                        "class",
                        "rounded-lg bg-indigo-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-indigo-700",
                    )
                    .child(Node::Text(submit_label)),
            )),
    ));

    let dialog = Element::new("div")
        .attr("id", &modal_id)
        .attr("hidden", "true")
        .attr("role", "dialog")
        .attr("aria-modal", "true")
        .attr("yav:escape", "close")
        .attr("yav:click-outside", "close")
        .attr(
            "class",
            "hidden fixed inset-0 z-50 flex items-center justify-center bg-slate-950/50 backdrop-blur-sm p-4",
        )
        .child(Node::Element(
            Element::new("div")
                .attr(
                    "class",
                    "w-full max-w-md rounded-2xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-2xl space-y-4",
                )
                .child(Node::Element(
                    Element::new("h3")
                        .attr("class", "text-lg font-bold text-slate-900 dark:text-white")
                        .child(Node::Text(props.title)),
                ))
                .child(Node::Element(form_el)),
        ));

    Node::Fragment(vec![Node::Element(trigger), Node::Element(dialog)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use yav_core::render_to_string;

    #[test]
    fn test_saas_ui_components_render_cleanly() {
        let ag = render_to_string(
            &avatar_group()
                .max_visible(2)
                .items([
                    AvatarGroupItem::new("Alice Smith"),
                    AvatarGroupItem::new("Bob Jones"),
                    AvatarGroupItem::new("Carol Lee"),
                ])
                .render(),
        );
        assert!(ag.contains("yav-avatar-group"));
        assert!(ag.contains("AS"));
        assert!(ag.contains("+1"));

        let sd = render_to_string(
            &status_dot(ServiceState::Operational)
                .label("API Live")
                .render(),
        );
        assert!(sd.contains("yav-status-dot"));
        assert!(sd.contains("API Live"));

        let qb = render_to_string(&quota_bar("Storage", 95, 100).unit("GB").render());
        assert!(qb.contains("bg-rose-500"));
        assert!(qb.contains("95 / 100 GB"));

        let kv = render_to_string(
            &key_value_list()
                .row(KeyValueRow::new("Region", "eu-west-1").monospace(true))
                .render(),
        );
        assert!(kv.contains("yav-kv-list"));
        assert!(kv.contains("eu-west-1"));

        let cf = render_to_string(
            &copy_field("yav_live_secret_987654")
                .label("API Key")
                .masked(true)
                .render(),
        );
        assert!(cf.contains("yav:copy=\"yav_live_secret_987654\""));
        assert!(cf.contains("yav_li••••••••7654"));

        let ti = render_to_string(&tag_input("labels").tags(["rust", "ssr"]).render());
        assert!(ti.contains("yav-tag-input"));
        assert!(ti.contains("rust, ssr"));

        let cp = render_to_string(&color_picker("accent", "#4f46e5").render());
        assert!(cp.contains("yav-color-picker"));
        assert!(cp.contains("#4f46e5"));

        let ab = render_to_string(
            &announcement_banner("rel-banner", "Yav 0.2 is live!")
                .cta("Read notes", "/releases")
                .render(),
        );
        assert!(ab.contains("data-dismiss=\"#rel-banner\""));

        let nc = render_to_string(
            &notification_center("inbox")
                .item(NotificationItem::new("Deploy", "Build passed", "2m"))
                .render(),
        );
        assert!(nc.contains("yav:toggle=\"#inbox-panel\""));
        assert!(nc.contains("Build passed"));

        let af = render_to_string(
            &activity_feed()
                .event(ActivityEvent::new("Isaac", "merged", "PR #42", "just now"))
                .render(),
        );
        assert!(af.contains("yav-activity-feed"));
        assert!(af.contains("PR #42"));

        let pt_static = render_to_string(
            &pricing_table()
                .plan(PricingPlan::new("Pro", "$29/mo").features(["Unlimited boards"]))
                .render(),
        );
        assert!(pt_static.contains("yav-pricing-table"));
        assert!(!pt_static.contains("yav:state"));

        let pt_dyn = render_to_string(
            &pricing_table()
                .interactive(true)
                .plan(PricingPlan::new("Pro", "$29/mo").price_yearly("$23/mo"))
                .render(),
        );
        assert!(pt_dyn.contains("yav:state=\"annual:false\""));

        let tv = render_to_string(
            &tree_view()
                .node(TreeNode::new("crates").child(TreeNode::new("yav-ui").badge("96+")))
                .render(),
        );
        assert!(tv.contains("yav-tree-view"));
        assert!(tv.contains("<details"));

        let sb = render_to_string(
            &split_button("export-btn", "Export CSV", "/export.csv")
                .action(SplitAction::new("Export PDF", "/report.pdf"))
                .render(),
        );
        assert!(sb.contains("yav-split-button"));
        assert!(sb.contains("yav:toggle=\"#export-btn-menu\""));

        let cd = render_to_string(&countdown(2, 14, 30, 5).label("Sprint Ends").render());
        assert!(cd.contains("yav-countdown"));
        assert!(cd.contains("02d"));
    }

    #[test]
    fn test_saas_rsx_props_adapters() {
        let html = render_to_string(&Node::Fragment(vec![
            QuotaBar(QuotaBarProps {
                label: "Storage".into(),
                used: 3,
                limit: 10,
                unit: "GB".into(),
                ..Default::default()
            }),
            StatusDot(StatusDotProps {
                state: ServiceState::Operational,
                label: Some("Live SQLite".into()),
                ..Default::default()
            }),
            CopyField(CopyFieldProps {
                label: Some("API Key".into()),
                value: "yav_live_123".into(),
                masked: true,
                ..Default::default()
            }),
            AnnouncementBanner(AnnouncementBannerProps {
                id: "rel".into(),
                message: "v0.2 live".into(),
                cta_label: Some("Read".into()),
                cta_href: Some("/about".into()),
                ..Default::default()
            }),
            Countdown(CountdownProps {
                days: 1,
                hours: 2,
                minutes: 3,
                seconds: 4,
                label: Some("Launch".into()),
                ..Default::default()
            }),
        ]));
        assert!(html.contains("yav-quota-bar"));
        assert!(html.contains("yav-status-dot"));
        assert!(html.contains("yav-copy-field"));
        assert!(html.contains("yav-announcement-banner"));
        assert!(html.contains("yav-countdown"));
    }
}
