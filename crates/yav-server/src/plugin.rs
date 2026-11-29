//! Plugin system for the Yav web framework.
//!
//! Provides a trait-based plugin architecture with lifecycle hooks that lets
//! third-party crates extend a `YavApp` in a composable, modular way.
//!
//! ## Quick start
//!
//! ```rust,ignore
//! use yav::prelude::*;
//!
//! struct AnalyticsPlugin;
//!
//! impl YavPlugin for AnalyticsPlugin {
//!     fn name(&self) -> &str { "analytics" }
//!
//!     fn on_request(&self, req: &axum::extract::Request) {
//!         println!("→ {} {}", req.method(), req.uri());
//!     }
//! }
//!
//! let app = YavApp::new().plugin(AnalyticsPlugin);
//! ```

use axum::{extract::Request, response::Response};
use std::collections::HashMap;
use std::sync::Arc;

/// Trait that all Yav plugins must implement.
///
/// Only `name()` is required — all lifecycle hooks have default no-op implementations.
pub trait YavPlugin: Send + Sync + 'static {
    /// Unique plugin name used for registration and diagnostics.
    fn name(&self) -> &str;

    /// Human-readable version string (e.g. "0.1.0").
    fn version(&self) -> &str {
        "0.0.0"
    }

    /// Brief description of the plugin.
    fn description(&self) -> &str {
        ""
    }

    /// Called once when the plugin is registered with the app, before the
    /// server starts listening. Use this to initialize state, register routes,
    /// or add middleware.
    fn on_startup(&self) {}

    /// Called once when the server is shutting down gracefully.
    fn on_shutdown(&self) {}

    /// Called on every incoming request before it reaches the route handler.
    /// Returning `None` lets the request continue; returning `Some(response)`
    /// short-circuits and sends that response immediately.
    fn on_request(&self, _req: &Request) -> Option<Response> {
        None
    }

    /// Called after the route handler has produced a response, before it is
    /// sent to the client. The plugin can inspect or replace the response.
    fn on_response(&self, response: Response) -> Response {
        response
    }

    /// Called when an error occurs during request processing.
    fn on_error(&self, _error: &dyn std::error::Error) {}

    /// Return configuration keys this plugin reads from `yav.toml`.
    fn config_keys(&self) -> Vec<&str> {
        Vec::new()
    }

    /// Receive parsed configuration values from `yav.toml`.
    fn configure(&self, _config: &HashMap<String, String>) {}
}

/// Metadata about a registered plugin.
#[derive(Debug, Clone)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
}

/// Central plugin registry that manages plugin lifecycle.
#[derive(Clone, Default)]
pub struct PluginRegistry {
    plugins: Vec<Arc<dyn YavPlugin>>,
    enabled: HashMap<String, bool>,
}

impl PluginRegistry {
    /// Create a new empty plugin registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a plugin. Returns an error if a plugin with the same name
    /// is already registered.
    pub fn register(&mut self, plugin: impl YavPlugin) -> Result<(), String> {
        let name = plugin.name().to_string();
        if self.plugins.iter().any(|p| p.name() == name) {
            return Err(format!("Plugin '{name}' is already registered"));
        }
        self.enabled.insert(name, true);
        self.plugins.push(Arc::new(plugin));
        Ok(())
    }

    /// Disable a plugin by name (it stays registered but hooks are skipped).
    pub fn disable(&mut self, name: &str) -> bool {
        if let Some(v) = self.enabled.get_mut(name) {
            *v = false;
            true
        } else {
            false
        }
    }

    /// Re-enable a previously disabled plugin.
    pub fn enable(&mut self, name: &str) -> bool {
        if let Some(v) = self.enabled.get_mut(name) {
            *v = true;
            true
        } else {
            false
        }
    }

    /// Check whether a plugin is currently enabled.
    pub fn is_enabled(&self, name: &str) -> bool {
        self.enabled.get(name).copied().unwrap_or(false)
    }

    /// List all registered plugins with their metadata.
    pub fn list(&self) -> Vec<PluginInfo> {
        self.plugins
            .iter()
            .map(|p| PluginInfo {
                name: p.name().to_string(),
                version: p.version().to_string(),
                description: p.description().to_string(),
                enabled: self.is_enabled(p.name()),
            })
            .collect()
    }

    /// Return the number of registered plugins.
    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    /// Check if the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Fire `on_startup` for all enabled plugins.
    pub fn startup(&self) {
        for plugin in &self.plugins {
            if self.is_enabled(plugin.name()) {
                plugin.on_startup();
            }
        }
    }

    /// Fire `on_shutdown` for all enabled plugins (in reverse order).
    pub fn shutdown(&self) {
        for plugin in self.plugins.iter().rev() {
            if self.is_enabled(plugin.name()) {
                plugin.on_shutdown();
            }
        }
    }

    /// Run the `on_request` hook chain. Returns `Some(Response)` if any
    /// plugin short-circuits the request.
    pub fn on_request(&self, req: &Request) -> Option<Response> {
        for plugin in &self.plugins {
            if self.is_enabled(plugin.name()) {
                if let Some(resp) = plugin.on_request(req) {
                    return Some(resp);
                }
            }
        }
        None
    }

    /// Run the `on_response` hook chain, threading the response through
    /// each enabled plugin.
    pub fn on_response(&self, mut response: Response) -> Response {
        for plugin in &self.plugins {
            if self.is_enabled(plugin.name()) {
                response = plugin.on_response(response);
            }
        }
        response
    }

    /// Notify all enabled plugins of an error.
    pub fn on_error(&self, error: &dyn std::error::Error) {
        for plugin in &self.plugins {
            if self.is_enabled(plugin.name()) {
                plugin.on_error(error);
            }
        }
    }

    /// Push configuration to all enabled plugins.
    pub fn configure_all(&self, config: &HashMap<String, String>) {
        for plugin in &self.plugins {
            if self.is_enabled(plugin.name()) {
                let keys = plugin.config_keys();
                if !keys.is_empty() {
                    let subset: HashMap<String, String> = config
                        .iter()
                        .filter(|(k, _)| keys.iter().any(|pk| k.starts_with(pk)))
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    if !subset.is_empty() {
                        plugin.configure(&subset);
                    }
                }
            }
        }
    }
}

impl std::fmt::Debug for PluginRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginRegistry")
            .field("count", &self.plugins.len())
            .field(
                "names",
                &self
                    .plugins
                    .iter()
                    .map(|p| p.name().to_string())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestPlugin {
        name: &'static str,
    }

    impl YavPlugin for TestPlugin {
        fn name(&self) -> &str {
            self.name
        }
        fn version(&self) -> &str {
            "1.0.0"
        }
        fn description(&self) -> &str {
            "A test plugin"
        }
    }

    #[test]
    fn test_plugin_registry_lifecycle() {
        let mut registry = PluginRegistry::new();
        assert!(registry.is_empty());

        registry.register(TestPlugin { name: "analytics" }).unwrap();
        registry.register(TestPlugin { name: "logger" }).unwrap();
        assert_eq!(registry.len(), 2);
        assert!(!registry.is_empty());

        // Duplicate registration fails
        let err = registry
            .register(TestPlugin { name: "analytics" })
            .unwrap_err();
        assert!(err.contains("already registered"));

        let list = registry.list();
        assert_eq!(list.len(), 2);
        assert!(list[0].enabled);
        assert_eq!(list[0].name, "analytics");
        assert_eq!(list[0].version, "1.0.0");
    }

    #[test]
    fn test_plugin_enable_disable() {
        let mut registry = PluginRegistry::new();
        registry.register(TestPlugin { name: "cache" }).unwrap();

        assert!(registry.is_enabled("cache"));

        registry.disable("cache");
        assert!(!registry.is_enabled("cache"));

        registry.enable("cache");
        assert!(registry.is_enabled("cache"));

        // Non-existent plugin
        assert!(!registry.disable("nonexistent"));
        assert!(!registry.enable("nonexistent"));
    }

    #[test]
    fn test_plugin_startup_shutdown() {
        use std::sync::atomic::{AtomicU32, Ordering};

        static STARTUP_COUNT: AtomicU32 = AtomicU32::new(0);
        static SHUTDOWN_COUNT: AtomicU32 = AtomicU32::new(0);

        struct LifecyclePlugin;
        impl YavPlugin for LifecyclePlugin {
            fn name(&self) -> &str {
                "lifecycle"
            }
            fn on_startup(&self) {
                STARTUP_COUNT.fetch_add(1, Ordering::SeqCst);
            }
            fn on_shutdown(&self) {
                SHUTDOWN_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        }

        let mut registry = PluginRegistry::new();
        registry.register(LifecyclePlugin).unwrap();

        registry.startup();
        assert_eq!(STARTUP_COUNT.load(Ordering::SeqCst), 1);

        registry.shutdown();
        assert_eq!(SHUTDOWN_COUNT.load(Ordering::SeqCst), 1);
    }
}
