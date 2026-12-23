//! Network and data-collection preference keys (ARCH_UI_012, ARCH_UI_015).
//!
//! These are user preferences, not design settings: they are stored in the user's preferences
//! file and never travel with a project. No key holds a secret. A provider token lives in the
//! desktop secret service or in an environment variable, and a preference only names it. No key
//! sends crash reports: a crash report leaves the machine only by the user's action after each
//! crash. The release and issue addresses of the ticad repository are build constants.
//!
//! A packager turns the update notification off by default by building with the environment
//! variable `TICAD_UPDATE_NOTIFY_DEFAULT=off`.

use crate::prefs::{PrefValue, Schema, SettingDef};

/// Preference path: tell the user about new ticad releases.
pub const PREF_UPDATES_NOTIFY: &str = "updates.notify";
/// Preference path: tell the user about plugin updates.
pub const PREF_UPDATES_NOTIFY_PLUGINS: &str = "updates.notify_plugins";
/// Preference path: count pre-releases as updates.
pub const PREF_UPDATES_INCLUDE_PRERELEASES: &str = "updates.include_prereleases";
/// Preference path: send anonymous usage data.
pub const PREF_USAGE_SEND: &str = "usage.send";
/// Preference path: address that receives usage data.
pub const PREF_USAGE_ENDPOINT: &str = "usage.endpoint";
/// Preference path: plugin package repositories.
pub const PREF_PACKAGES_REPOSITORIES: &str = "packages.repositories";
/// Preference path: part search providers.
pub const PREF_PARTS_PROVIDERS: &str = "parts.providers";
/// Preference path: folder holding the user documentation.
pub const PREF_HELP_DOCS_ROOT: &str = "help.docs_root";

/// Register the network and data-collection preference keys in `schema`.
pub fn register(schema: &mut Schema) {
    register_with_packager_option(schema, option_env!("TICAD_UPDATE_NOTIFY_DEFAULT"));
}

/// [`register`] with the packager's build option given by the caller. Unset or empty leaves the
/// update notification on. Any value other than `on`, `true`, `yes` or `1` turns it off, so that
/// a misspelt option never leaves the release check running.
pub fn register_with_packager_option(schema: &mut Schema, update_notify: Option<&str>) {
    let notify = update_notify.is_none_or(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "" | "on" | "true" | "yes" | "1")
    });
    let off = || PrefValue::Bool(false);
    let empty = || PrefValue::String(String::new());
    let none = || PrefValue::StringList(Vec::new());
    for (path, page, title, description, default) in [
        (
            PREF_UPDATES_NOTIFY,
            "Updates",
            "Notify about new releases",
            "Read the releases of the ticad GitHub repository once a day and say when a newer one exists.",
            PrefValue::Bool(notify),
        ),
        (
            PREF_UPDATES_NOTIFY_PLUGINS,
            "Updates",
            "Notify about plugin updates",
            "Say when an installed plugin has a newer version in its repository.",
            PrefValue::Bool(true),
        ),
        (
            PREF_UPDATES_INCLUDE_PRERELEASES,
            "Updates",
            "Include pre-releases",
            "Treat pre-releases as updates.",
            off(),
        ),
        (
            PREF_USAGE_SEND,
            "Data Collection",
            "Send anonymous usage data",
            "Send anonymous usage data to the address below. Nothing is sent without an address.",
            off(),
        ),
        (
            PREF_USAGE_ENDPOINT,
            "Data Collection",
            "Usage data address",
            "Address that receives usage data (empty for none).",
            empty(),
        ),
        (
            PREF_PACKAGES_REPOSITORIES,
            "Packages",
            "Package repositories",
            "Addresses of plugin package repositories. Do not put passwords or tokens in them.",
            none(),
        ),
        (
            PREF_PARTS_PROVIDERS,
            "Part Providers",
            "Part providers",
            "Part search providers. Name a token's environment variable or secret, never the token.",
            none(),
        ),
        (
            PREF_HELP_DOCS_ROOT,
            "Help",
            "Documentation folder",
            "Folder holding the user documentation (empty for the installed copy).",
            empty(),
        ),
    ] {
        // Already registered keys are left as they are.
        let _ = schema.register(SettingDef::new(path, page, title, description, default));
    }
}
