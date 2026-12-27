//! # YAV UI
//!
//! Official UI component library for the Yav web framework.
//!
//! Provides accessible, customizable, server-rendered components styled with
//! Tailwind CSS utility classes and design tokens.
//!
//! ## Cargo Feature Groups
//! `default = ["full"]` enables every component family for backwards compatibility.
//! Downstream apps can opt into smaller builds via `--no-default-features --features core`
//! and selectively enabling `forms`, `data`, `charts`, `editors`, `saas`, or `experimental-3d`.
//!
//! ## Components
//! - **Button**: [`struct@Button`]
//! - **Card**: [`struct@Card`], [`struct@CardHeader`], [`struct@CardTitle`], [`struct@CardDescription`], [`struct@CardContent`], [`struct@CardFooter`]
//! - **Input & Form Controls**: [`struct@Input`], [`struct@Textarea`], [`struct@Select`], [`struct@Checkbox`], [`struct@Radio`], [`struct@Slider`], [`struct@RangeSlider`], [`struct@Switch`]
//! - **Layout**: [`struct@Container`], [`struct@Stack`], [`struct@Grid`], [`struct@Separator`]
//! - **Navigation**: [`struct@Link`], [`struct@Navbar`], [`struct@Sidebar`], [`struct@Breadcrumbs`], [`struct@Tabs`]
//! - **Feedback**: [`struct@Alert`], [`struct@Badge`], [`struct@Loading`], [`struct@Skeleton`], [`struct@ProgressBar`], [`struct@EmptyState`]
//! - **Overlay**: [`struct@Dialog`], [`struct@Drawer`], [`struct@Dropdown`], [`struct@Popover`], [`struct@Tooltip`]
//! - **Data Display**: [`struct@Table`], [`struct@Pagination`], [`struct@Avatar`]
//! - **Forms**: [`struct@Form`], [`struct@Label`], [`struct@FormGroup`]
//! - **Syntax Highlighting**: [`struct@CodeBlock`]
//! - **Cursor & 3D Interactive**: [`struct@CursorSpotlight`], [`struct@TiltPlate`], [`struct@Magnetic`], [`struct@CursorFollower`]
//! - **Motion & Spring Physics**: [`struct@Motion`], [`struct@CountUp`], [`struct@AnimatedBar`], [`struct@TypewriterCode`], [`struct@ScrollProgressBar`]
//! - **Multi-Theme System**: [`Theme`], [`ThemePreset`], [`struct@ThemeSelector`], [`struct@ThemeToggle`]

// ── Core family (feature = "core") ───────────────────────────────────────────
#[cfg(feature = "core")]
pub mod button;
#[cfg(feature = "core")]
pub mod card;
#[cfg(feature = "core")]
pub mod command;
#[cfg(feature = "core")]
pub mod cookie_consent;
#[cfg(feature = "core")]
pub mod cursor;
#[cfg(feature = "core")]
pub mod devtools;
#[cfg(feature = "core")]
pub mod feedback;
#[cfg(feature = "core")]
pub mod floating;
#[cfg(feature = "core")]
pub mod font;
#[cfg(feature = "core")]
pub mod image;
#[cfg(feature = "core")]
pub mod islands;
#[cfg(feature = "core")]
pub mod layout;
#[cfg(feature = "core")]
pub mod meta;
#[cfg(feature = "core")]
pub mod motion;
#[cfg(feature = "core")]
pub mod navigation;
#[cfg(feature = "core")]
pub mod overlay;
#[cfg(feature = "core")]
pub mod spotlight_tour;
#[cfg(feature = "core")]
pub mod stepper;
#[cfg(feature = "core")]
pub mod theme;
#[cfg(feature = "core")]
pub mod toast;
pub mod utils;

// ── Forms family (feature = "forms") ─────────────────────────────────────────
#[cfg(feature = "forms")]
pub mod form;
#[cfg(feature = "forms")]
pub mod form_builder;
#[cfg(feature = "forms")]
pub mod input;
#[cfg(feature = "forms")]
pub mod signature_pad;
#[cfg(feature = "forms")]
pub mod widgets;

// ── Data family (feature = "data") ───────────────────────────────────────────
#[cfg(feature = "data")]
pub mod ai_filter_bar;
#[cfg(feature = "data")]
pub mod calendar;
#[cfg(feature = "data")]
pub mod carousel;
#[cfg(feature = "data")]
pub mod code_block;
#[cfg(feature = "data")]
pub mod data;
#[cfg(feature = "data")]
pub mod datagrid;
#[cfg(feature = "data")]
pub mod image_compare;
#[cfg(feature = "data")]
pub mod json_tree;
#[cfg(feature = "data")]
pub mod kanban;
#[cfg(feature = "data")]
pub mod log_viewer;
#[cfg(feature = "data")]
pub mod pdf_viewer;
#[cfg(feature = "data")]
pub mod spreadsheet;
#[cfg(feature = "data")]
pub mod terminal;
#[cfg(feature = "data")]
pub mod timeline;
#[cfg(feature = "data")]
pub mod virtual_list;

// ── Charts & Spatial family (feature = "charts") ─────────────────────────────
#[cfg(feature = "charts")]
pub mod audio_waveform;
#[cfg(feature = "charts")]
pub mod charts;
#[cfg(feature = "charts")]
pub mod charts_advanced;
#[cfg(feature = "charts")]
pub mod flow_canvas;
#[cfg(feature = "charts")]
pub mod gantt_chart;
#[cfg(feature = "charts")]
pub mod hex_grid;
#[cfg(feature = "charts")]
pub mod org_chart;
#[cfg(feature = "charts")]
pub mod vector_map;

// ── Editors & Media family (feature = "editors") ─────────────────────────────
#[cfg(feature = "editors")]
pub mod code_playground;
#[cfg(feature = "editors")]
pub mod markdown_editor;
#[cfg(feature = "editors")]
pub mod media_diff;
#[cfg(feature = "editors")]
pub mod media_recorder;
#[cfg(feature = "editors")]
pub mod rich_editor;
#[cfg(feature = "editors")]
pub mod whiteboard;

// ── SaaS family (feature = "saas") ───────────────────────────────────────────
#[cfg(feature = "saas")]
pub mod saas;

// ── Experimental 3D family (feature = "experimental-3d") ─────────────────────
#[cfg(feature = "experimental-3d")]
pub mod model_viewer_3d;

// ── Re-exports ───────────────────────────────────────────────────────────────
#[cfg(feature = "data")]
pub use ai_filter_bar::{AiFilterBar, AiFilterToken};
#[cfg(feature = "charts")]
pub use audio_waveform::AudioWaveform;
#[cfg(feature = "core")]
pub use button::{button, Button, ButtonProps};
#[cfg(feature = "data")]
pub use calendar::{Calendar, CalendarEvent, CalendarProps, Scheduler, TimeSlot};
#[cfg(feature = "core")]
pub use card::{
    card, card_content, card_description, card_footer, card_header, card_title, stat_card, Card,
    CardContent, CardContentProps, CardDescription, CardDescriptionProps, CardFooter,
    CardFooterProps, CardHeader, CardHeaderProps, CardProps, CardTitle, CardTitleProps, StatCard,
    StatCardProps, StatTrend, StatTrendDirection,
};
#[cfg(feature = "data")]
pub use carousel::{carousel, carousel_script, Carousel, CarouselProps, CarouselSlide};
#[cfg(feature = "charts")]
pub use charts::{
    bar_chart, donut_chart, line_chart, sparkline, BarChart, BarChartProps, ChartPoint, DonutChart,
    DonutChartProps, LineChart, LineChartProps, Sparkline, SparklineProps,
};
#[cfg(feature = "charts")]
pub use charts_advanced::{Heatmap, HeatmapCell, RadarChart, SankeyChart, SankeyLink, SankeyNode};
#[cfg(feature = "data")]
pub use code_block::{code_block, CodeBlock, CodeBlockProps, CodeLanguage};
#[cfg(feature = "editors")]
pub use code_playground::{code_playground, CodePlayground, PlaygroundTheme};
#[cfg(feature = "core")]
pub use command::{
    command_menu, command_palette_script, CommandGroup, CommandGroupProps, CommandItem,
    CommandItemProps, CommandMenu, CommandMenuProps,
};
#[cfg(feature = "core")]
pub use cookie_consent::{cookie_consent, CookieConsent};
#[cfg(feature = "core")]
pub use cursor::{
    cursor_follower, cursor_spotlight, magnetic, tilt_plate, CursorFollower, CursorFollowerProps,
    CursorSpotlight, CursorSpotlightProps, Magnetic, MagneticProps, TiltPlate, TiltPlateProps,
};
#[cfg(feature = "data")]
pub use data::{
    avatar, pagination, table, table_cell, table_header_cell, table_row, Avatar, AvatarProps,
    AvatarStatus, CellAlign, Pagination, PaginationProps, Table, TableCell, TableProps, TableRow,
};
#[cfg(feature = "data")]
pub use datagrid::{data_grid, DataGrid, DataGridColumn, DataGridProps};
#[cfg(feature = "core")]
pub use devtools::{DevTools, DevToolsProps};
#[cfg(feature = "core")]
pub use feedback::{
    alert, badge, empty_state, loading, progress_bar, skeleton, Alert, AlertProps, AlertVariant,
    Badge, BadgeProps, BadgeVariant, EmptyState, EmptyStateProps, Loading, LoadingProps,
    ProgressBar, ProgressBarProps, Skeleton, SkeletonProps,
};
#[cfg(feature = "core")]
pub use floating::{
    floating_script, popover, tooltip, Placement, Popover, PopoverProps, Tooltip, TooltipProps,
};
#[cfg(feature = "charts")]
pub use flow_canvas::{FlowCanvas, FlowCanvasProps, FlowEdge, FlowNode};
#[cfg(feature = "core")]
pub use font::{FallbackMetrics, FontDisplay, GoogleFont, LocalFont};
#[cfg(feature = "forms")]
pub use form::{
    form, form_group, label, CsrfToken, Form, FormField, FormFieldProps, FormGroup, FormGroupProps,
    FormMethod, FormProps, Label, LabelProps,
};
#[cfg(feature = "forms")]
pub use form_builder::DynamicForm;
#[cfg(feature = "charts")]
pub use gantt_chart::{gantt_chart, GanttChart, GanttTask, GanttViewMode};
#[cfg(feature = "charts")]
pub use hex_grid::{hex_grid, HexCoord, HexGrid, HexTile};
#[cfg(feature = "core")]
pub use image::{image, Image, ImageProps};
#[cfg(feature = "data")]
pub use image_compare::{image_compare_slider, ImageCompareSlider};
#[cfg(feature = "forms")]
pub use input::{
    checkbox, input, radio, range_slider, select, slider, switch, textarea, Checkbox,
    CheckboxProps, Input, InputProps, Radio, RadioProps, RangeSlider, RangeSliderProps, Select,
    SelectOption, SelectProps, Slider, SliderProps, Switch, SwitchProps, Textarea, TextareaProps,
};
#[cfg(feature = "core")]
pub use islands::{
    web_components_script, Accordion, AccordionItem, AccordionItemProps, AccordionProps,
    ClientDirective, Counter, CounterProps, Island, IslandProps,
};
#[cfg(feature = "data")]
pub use json_tree::{json_tree_viewer, JsonTreeViewer};
#[cfg(feature = "data")]
pub use kanban::{KanbanBoard, KanbanBoardProps, KanbanCard, KanbanColumn};
#[cfg(feature = "core")]
pub use layout::{
    container, grid, hstack, separator, stack, vstack, Container, ContainerProps, ContainerSize,
    Grid, GridProps, Orientation, Separator, SeparatorProps, Stack, StackAlign, StackDirection,
    StackJustify, StackProps,
};
#[cfg(feature = "data")]
pub use log_viewer::{LogEntry, LogLevel, LogViewer};
#[cfg(feature = "editors")]
pub use markdown_editor::{sanitize_preview_html, MarkdownEditor};
#[cfg(feature = "editors")]
pub use media_diff::{
    compute_line_diff, DiffLine, DiffViewer, MediaChapter, MediaPlayer, SubtitleTrack,
};
#[cfg(feature = "editors")]
pub use media_recorder::{media_recorder, AudioFormat, MediaRecorder};
#[cfg(feature = "core")]
pub use meta::{MetaTags, MetaTagsProps, Metadata, TwitterCard};
#[cfg(feature = "experimental-3d")]
pub use model_viewer_3d::{model_viewer_3d, ModelMesh3D, ModelViewer3D, Point3D};
#[cfg(feature = "core")]
pub use motion::{
    animated_bar, count_up, motion, motion_group, motion_script, scroll_progress_bar,
    typewriter_code, AnimatedBar, AnimatedBarProps, CountUp, CountUpProps, Motion, MotionGroup,
    MotionGroupProps, MotionProps, MotionState, ScrollProgressBar, ScrollProgressBarProps,
    Transition, TypewriterCode, TypewriterCodeProps,
};
#[cfg(feature = "core")]
pub use navigation::{
    breadcrumbs, client_router_script, link, nav_item, navbar, navbar_brand, sidebar, sidebar_item,
    tabs, BreadcrumbItem, Breadcrumbs, BreadcrumbsProps, Link, LinkProps, NavItem, Navbar,
    NavbarBrand, NavbarProps, Sidebar, SidebarItem, SidebarItemProps, SidebarProps, TabItem, Tabs,
    TabsProps,
};
#[cfg(feature = "charts")]
pub use org_chart::{OrgChart, OrgChartProps, OrgNode, OrgOrientation};
#[cfg(feature = "core")]
pub use overlay::{
    dialog, drawer, dropdown, dropdown_item, Dialog, DialogProps, Drawer, DrawerPlacement,
    DrawerProps, Dropdown, DropdownItem, DropdownProps,
};
#[cfg(feature = "data")]
pub use pdf_viewer::{pdf_viewer, PdfAnnotation, PdfViewer};
#[cfg(feature = "editors")]
pub use rich_editor::{AiChat, AiChatBubble, AiChatProps, RichTextEditor, RichTextEditorProps};
#[cfg(feature = "saas")]
pub use saas::{
    activity_feed, announcement_banner, avatar_group, color_picker, copy_field, countdown,
    key_value_list, notification_center, pricing_table, quota_bar, split_button, status_dot,
    tag_input, tree_view, ActivityEvent, ActivityFeed, ActivityFeedProps, AnnouncementBanner,
    AnnouncementBannerProps, AvatarGroup, AvatarGroupItem, AvatarGroupProps, BannerTone,
    ColorPicker, ColorPickerProps, CommandPalette, CommandPaletteItem, CommandPaletteProps,
    CopyField, CopyFieldProps, Countdown, CountdownProps, FormModal, FormModalProps, KeyValueList,
    KeyValueListProps, KeyValueRow, NotificationCenter, NotificationCenterProps, NotificationItem,
    PricingPlan, PricingTable, PricingTableProps, QuotaBar, QuotaBarProps, ServiceState,
    SplitAction, SplitButton, SplitButtonProps, StatusDot, StatusDotProps, TagInput, TagInputProps,
    TreeNode, TreeView, TreeViewProps,
};
#[cfg(feature = "forms")]
pub use signature_pad::{signature_pad, SignaturePad};
#[cfg(feature = "core")]
pub use spotlight_tour::{spotlight_tour, SpotlightTour, TourPlacement, TourStep};
#[cfg(feature = "data")]
pub use spreadsheet::Spreadsheet;
#[cfg(feature = "core")]
pub use stepper::{stepper, StepItem, StepStatus, Stepper, StepperProps};
#[cfg(feature = "data")]
pub use terminal::{parse_ansi, AnsiSpan, Terminal, TerminalProps};
#[cfg(feature = "core")]
pub use theme::{
    anti_fouc_script, reduced_motion_style, semantic_tokens_style, theme_selector, theme_toggle,
    BorderRadii, ColorPalette, SpacingScale, Theme, ThemePreset, ThemeSelector, ThemeSelectorProps,
    ThemeToggle, ThemeToggleProps, Typography,
};
#[cfg(feature = "data")]
pub use timeline::{timeline, Timeline, TimelineItem, TimelineStatus};
#[cfg(feature = "core")]
pub use toast::{toast_script, Toast, ToastContainer, ToastContainerProps, ToastLevel, ToastProps};
#[cfg(feature = "charts")]
pub use vector_map::{vector_map, MapPin, MapRegion, VectorMap};
#[cfg(feature = "data")]
pub use virtual_list::{VirtualList, VirtualListProps};
#[cfg(feature = "editors")]
pub use whiteboard::{Whiteboard, WhiteboardElement, WhiteboardTool};
#[cfg(feature = "forms")]
pub use widgets::{
    Combobox, ComboboxProps, DatePicker, DatePickerProps, FileDropzone, FileDropzoneProps,
    InputOtp, InputOtpProps, Kbd, KbdProps, ResizablePanels, ResizablePanelsProps, Sheet,
    SheetProps,
};

/// Visual variant styling for buttons, badges, and alerts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Variant {
    #[default]
    Primary,
    Secondary,
    Outline,
    Ghost,
    Danger,
    Success,
    Warning,
}

/// Type alias for [`Variant`] when used in button contexts.
pub type ButtonVariant = Variant;

/// Sizing scale for buttons, inputs, badges, and avatars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Size {
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

/// Convenience prelude module bringing common UI components and types into scope.
pub mod prelude {
    #[cfg(feature = "data")]
    pub use crate::ai_filter_bar::{AiFilterBar, AiFilterToken};
    #[cfg(feature = "charts")]
    pub use crate::audio_waveform::AudioWaveform;
    #[cfg(feature = "core")]
    pub use crate::button::{button, Button, ButtonProps};
    #[cfg(feature = "data")]
    pub use crate::calendar::{Calendar, CalendarEvent, CalendarProps, Scheduler, TimeSlot};
    #[cfg(feature = "core")]
    pub use crate::card::{
        card, stat_card, Card, CardContent, CardContentProps, CardDescription,
        CardDescriptionProps, CardFooter, CardFooterProps, CardHeader, CardHeaderProps, CardProps,
        CardTitle, CardTitleProps, StatCard, StatCardProps, StatTrend, StatTrendDirection,
    };
    #[cfg(feature = "data")]
    pub use crate::carousel::{carousel, carousel_script, Carousel, CarouselProps, CarouselSlide};
    #[cfg(feature = "charts")]
    pub use crate::charts::{
        bar_chart, donut_chart, line_chart, sparkline, BarChart, BarChartProps, ChartPoint,
        DonutChart, DonutChartProps, LineChart, LineChartProps, Sparkline, SparklineProps,
    };
    #[cfg(feature = "charts")]
    pub use crate::charts_advanced::{
        Heatmap, HeatmapCell, RadarChart, SankeyChart, SankeyLink, SankeyNode,
    };
    #[cfg(feature = "data")]
    pub use crate::code_block::{code_block, CodeBlock, CodeBlockProps, CodeLanguage};
    #[cfg(feature = "editors")]
    pub use crate::code_playground::{code_playground, CodePlayground, PlaygroundTheme};
    #[cfg(feature = "core")]
    pub use crate::command::{
        command_menu, command_palette_script, CommandGroup, CommandGroupProps, CommandItem,
        CommandItemProps, CommandMenu, CommandMenuProps,
    };
    #[cfg(feature = "core")]
    pub use crate::cookie_consent::{cookie_consent, CookieConsent};
    #[cfg(feature = "core")]
    pub use crate::cursor::{
        cursor_follower, cursor_spotlight, magnetic, tilt_plate, CursorFollower,
        CursorFollowerProps, CursorSpotlight, CursorSpotlightProps, Magnetic, MagneticProps,
        TiltPlate, TiltPlateProps,
    };
    #[cfg(feature = "data")]
    pub use crate::data::{
        avatar, pagination, table, Avatar, AvatarProps, Pagination, PaginationProps, Table,
        TableCell, TableProps, TableRow,
    };
    #[cfg(feature = "data")]
    pub use crate::datagrid::{data_grid, DataGrid, DataGridColumn, DataGridProps};
    #[cfg(feature = "core")]
    pub use crate::devtools::{DevTools, DevToolsProps};
    #[cfg(feature = "core")]
    pub use crate::feedback::{
        alert, badge, empty_state, loading, progress_bar, skeleton, Alert, AlertProps,
        AlertVariant, Badge, BadgeProps, BadgeVariant, EmptyState, EmptyStateProps, Loading,
        LoadingProps, ProgressBar, ProgressBarProps, Skeleton, SkeletonProps,
    };
    #[cfg(feature = "core")]
    pub use crate::floating::{
        floating_script, popover, tooltip, Placement, Popover, PopoverProps, Tooltip, TooltipProps,
    };
    #[cfg(feature = "charts")]
    pub use crate::flow_canvas::{FlowCanvas, FlowCanvasProps, FlowEdge, FlowNode};
    #[cfg(feature = "core")]
    pub use crate::font::{FallbackMetrics, FontDisplay, GoogleFont, LocalFont};
    #[cfg(feature = "forms")]
    pub use crate::form::{
        form, form_group, label, CsrfToken, Form, FormField, FormFieldProps, FormGroup,
        FormGroupProps, FormMethod, FormProps, Label, LabelProps,
    };
    #[cfg(feature = "forms")]
    pub use crate::form_builder::DynamicForm;
    #[cfg(feature = "charts")]
    pub use crate::gantt_chart::{gantt_chart, GanttChart, GanttTask, GanttViewMode};
    #[cfg(feature = "charts")]
    pub use crate::hex_grid::{hex_grid, HexCoord, HexGrid, HexTile};
    #[cfg(feature = "core")]
    pub use crate::image::{image, Image, ImageProps};
    #[cfg(feature = "data")]
    pub use crate::image_compare::{image_compare_slider, ImageCompareSlider};
    #[cfg(feature = "forms")]
    pub use crate::input::{
        checkbox, input, radio, range_slider, select, slider, switch, textarea, Checkbox,
        CheckboxProps, Input, InputProps, Radio, RadioProps, RangeSlider, RangeSliderProps, Select,
        SelectOption, SelectProps, Slider, SliderProps, Switch, SwitchProps, Textarea,
        TextareaProps,
    };
    #[cfg(feature = "core")]
    pub use crate::islands::{
        web_components_script, Accordion, AccordionItem, AccordionItemProps, AccordionProps,
        ClientDirective, Counter, CounterProps, Island, IslandProps,
    };
    #[cfg(feature = "data")]
    pub use crate::json_tree::{json_tree_viewer, JsonTreeViewer};
    #[cfg(feature = "data")]
    pub use crate::kanban::{KanbanBoard, KanbanBoardProps, KanbanCard, KanbanColumn};
    #[cfg(feature = "core")]
    pub use crate::layout::{
        container, grid, hstack, separator, stack, vstack, Container, ContainerProps,
        ContainerSize, Grid, GridProps, Orientation, Separator, SeparatorProps, Stack,
        StackDirection, StackProps,
    };
    #[cfg(feature = "data")]
    pub use crate::log_viewer::{LogEntry, LogLevel, LogViewer};
    #[cfg(feature = "editors")]
    pub use crate::markdown_editor::MarkdownEditor;
    #[cfg(feature = "editors")]
    pub use crate::media_diff::{
        compute_line_diff, DiffLine, DiffViewer, MediaChapter, MediaPlayer, SubtitleTrack,
    };
    #[cfg(feature = "editors")]
    pub use crate::media_recorder::{media_recorder, AudioFormat, MediaRecorder};
    #[cfg(feature = "core")]
    pub use crate::meta::{MetaTags, MetaTagsProps, Metadata, TwitterCard};
    #[cfg(feature = "experimental-3d")]
    pub use crate::model_viewer_3d::{model_viewer_3d, ModelMesh3D, ModelViewer3D, Point3D};
    #[cfg(feature = "core")]
    pub use crate::motion::{
        animated_bar, count_up, motion, motion_group, motion_script, scroll_progress_bar,
        typewriter_code, AnimatedBar, AnimatedBarProps, CountUp, CountUpProps, Motion, MotionGroup,
        MotionGroupProps, MotionProps, MotionState, ScrollProgressBar, ScrollProgressBarProps,
        Transition, TypewriterCode, TypewriterCodeProps,
    };
    #[cfg(feature = "core")]
    pub use crate::navigation::{
        breadcrumbs, client_router_script, link, nav_item, navbar, navbar_brand, sidebar,
        sidebar_item, tabs, BreadcrumbItem, Breadcrumbs, BreadcrumbsProps, Link, LinkProps,
        NavItem, Navbar, NavbarBrand, NavbarProps, Sidebar, SidebarItem, SidebarItemProps,
        SidebarProps, TabItem, Tabs, TabsProps,
    };
    #[cfg(feature = "charts")]
    pub use crate::org_chart::{OrgChart, OrgChartProps, OrgNode, OrgOrientation};
    #[cfg(feature = "core")]
    pub use crate::overlay::{
        dialog, drawer, dropdown, Dialog, DialogProps, Drawer, DrawerPlacement, DrawerProps,
        Dropdown, DropdownItem, DropdownProps,
    };
    #[cfg(feature = "data")]
    pub use crate::pdf_viewer::{pdf_viewer, PdfAnnotation, PdfViewer};
    #[cfg(feature = "editors")]
    pub use crate::rich_editor::{
        AiChat, AiChatBubble, AiChatProps, RichTextEditor, RichTextEditorProps,
    };
    #[cfg(feature = "saas")]
    pub use crate::saas::{
        activity_feed, announcement_banner, avatar_group, color_picker, copy_field, countdown,
        key_value_list, notification_center, pricing_table, quota_bar, split_button, status_dot,
        tag_input, tree_view, ActivityEvent, ActivityFeed, ActivityFeedProps, AnnouncementBanner,
        AnnouncementBannerProps, AvatarGroup, AvatarGroupItem, AvatarGroupProps, BannerTone,
        ColorPicker, ColorPickerProps, CommandPalette, CommandPaletteItem, CommandPaletteProps,
        CopyField, CopyFieldProps, Countdown, CountdownProps, FormModal, FormModalProps,
        KeyValueList, KeyValueListProps, KeyValueRow, NotificationCenter, NotificationCenterProps,
        NotificationItem, PricingPlan, PricingTable, PricingTableProps, QuotaBar, QuotaBarProps,
        ServiceState, SplitAction, SplitButton, SplitButtonProps, StatusDot, StatusDotProps,
        TagInput, TagInputProps, TreeNode, TreeView, TreeViewProps,
    };
    #[cfg(feature = "forms")]
    pub use crate::signature_pad::{signature_pad, SignaturePad};
    #[cfg(feature = "core")]
    pub use crate::spotlight_tour::{spotlight_tour, SpotlightTour, TourPlacement, TourStep};
    #[cfg(feature = "data")]
    pub use crate::spreadsheet::Spreadsheet;
    #[cfg(feature = "core")]
    pub use crate::stepper::{stepper, StepItem, StepStatus, Stepper, StepperProps};
    #[cfg(feature = "data")]
    pub use crate::terminal::{parse_ansi, AnsiSpan, Terminal, TerminalProps};
    #[cfg(feature = "core")]
    pub use crate::theme::{
        anti_fouc_script, reduced_motion_style, semantic_tokens_style, theme_selector,
        theme_toggle, Theme, ThemePreset, ThemeSelector, ThemeSelectorProps, ThemeToggle,
        ThemeToggleProps,
    };
    #[cfg(feature = "data")]
    pub use crate::timeline::{timeline, Timeline, TimelineItem, TimelineStatus};
    #[cfg(feature = "core")]
    pub use crate::toast::{
        toast_script, Toast, ToastContainer, ToastContainerProps, ToastLevel, ToastProps,
    };
    #[cfg(feature = "charts")]
    pub use crate::vector_map::{vector_map, MapPin, MapRegion, VectorMap};
    #[cfg(feature = "data")]
    pub use crate::virtual_list::{VirtualList, VirtualListProps};
    #[cfg(feature = "editors")]
    pub use crate::whiteboard::{Whiteboard, WhiteboardElement, WhiteboardTool};
    #[cfg(feature = "forms")]
    pub use crate::widgets::{
        Combobox, ComboboxProps, DatePicker, DatePickerProps, FileDropzone, FileDropzoneProps,
        InputOtp, InputOtpProps, Kbd, KbdProps, ResizablePanels, ResizablePanelsProps, Sheet,
        SheetProps,
    };
    pub use crate::{ButtonVariant, Size, Variant};
    pub use yav_core::prelude::*;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_variant_defaults() {
        assert_eq!(Variant::default(), Variant::Primary);
    }

    #[test]
    fn test_size_defaults() {
        assert_eq!(Size::default(), Size::Md);
    }

    #[cfg(feature = "core")]
    #[test]
    fn test_prelude_imports() {
        use crate::prelude::*;
        let btn = button("Hello").variant(Variant::Secondary).render();
        let html = render_to_string(&btn);
        assert!(html.contains("Hello"));
        assert!(html.contains("bg-gray-100"));
    }

    #[cfg(feature = "forms")]
    #[test]
    fn test_composite_page_rendering() {
        use crate::prelude::*;

        let page = container()
            .size(ContainerSize::Xl)
            .child(
                navbar()
                    .brand(NavbarBrand::new("/").label("Acme Inc"))
                    .item(NavItem::new("Home", "/").active(true))
                    .item(NavItem::new("Dashboard", "/dashboard")),
            )
            .child(
                stack()
                    .vertical()
                    .spacing(6)
                    .child(
                        alert()
                            .variant(Variant::Success)
                            .title("Welcome back!")
                            .message("Your account status is active."),
                    )
                    .child(
                        card()
                            .header(
                                CardHeader::new()
                                    .title(CardTitle::new("User Profile"))
                                    .description(CardDescription::new("Manage your details")),
                            )
                            .child(
                                CardContent::new().child(
                                    form()
                                        .action("/profile")
                                        .method(FormMethod::Post)
                                        .child(
                                            form_group(
                                                input()
                                                    .name("username")
                                                    .placeholder("Enter username"),
                                            )
                                            .label_text("Username")
                                            .help_text("Public display name"),
                                        )
                                        .child(
                                            button("Save Changes")
                                                .variant(Variant::Primary)
                                                .btn_type("submit"),
                                        ),
                                ),
                            ),
                    ),
            )
            .render();

        let html = render_to_string(&page);
        assert!(html.contains("Acme Inc"));
        assert!(html.contains("Welcome back!"));
        assert!(html.contains("User Profile"));
        assert!(html.contains("Public display name"));
        assert!(html.contains("Save Changes"));
    }
}
