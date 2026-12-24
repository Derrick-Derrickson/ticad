//! The features that may make outbound requests, and what the gate needs to know about each.

/// Address of the ticad repository, from the package metadata.
const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");

/// The only built-in endpoint: the releases list of the ticad GitHub repository, as its REST
/// interface serves it. Derived from the package metadata so the repository is named once.
pub fn release_url() -> String {
    format!("{}/releases", REPOSITORY_URL.replacen("//github.com/", "//api.github.com/repos/", 1))
}

/// Something ticad makes outbound requests for. Crash reporting is not here: it makes no request
/// (it opens the user's browser).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    UpdateCheck,
    UsageData,
    PackageRepository,
    ComponentDatabase,
    PartProvider,
}

impl Feature {
    pub const ALL: [Feature; 5] = [
        Feature::UpdateCheck,
        Feature::UsageData,
        Feature::PackageRepository,
        Feature::ComponentDatabase,
        Feature::PartProvider,
    ];

    /// Stable name, as written to the request log.
    pub fn id(self) -> &'static str {
        match self {
            Feature::UpdateCheck => "update_check",
            Feature::UsageData => "usage_data",
            Feature::PackageRepository => "package_repository",
            Feature::ComponentDatabase => "component_database",
            Feature::PartProvider => "part_provider",
        }
    }

    pub fn from_id(id: &str) -> Option<Feature> {
        Feature::ALL.into_iter().find(|f| f.id() == id)
    }

    /// The endpoint used when none is configured.
    pub(crate) fn built_in_endpoint(self) -> Option<String> {
        (self == Feature::UpdateCheck).then(release_url)
    }
}

/// The user's preferences for one feature, as the application hands them to the gate. The default
/// is off with nothing configured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureSetting {
    /// The preference that enables the feature is on.
    pub enabled: bool,
    /// Configured endpoints (`http` or `https`). The update check falls back to
    /// [`release_url`] when this is empty; no other feature has a fallback.
    pub endpoints: Vec<String>,
}
