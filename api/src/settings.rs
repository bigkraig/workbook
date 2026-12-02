use config::{Config, ConfigError};
use serde_derive::Deserialize;

#[derive(Debug, Deserialize, Clone)]
#[allow(unused)]
pub struct VehicleImporterSettings {
    pub cookie: String,
    pub cache_dir: String,
    pub vehicle_image_path: String,
}

#[derive(Debug, Deserialize, Clone)]
#[allow(unused)]
pub struct ApiSettings {
    pub bind_address: String,
    pub host: String,
}

#[derive(Debug, Deserialize, Clone)]
#[allow(unused)]
pub struct Vehicle {
    pub vehicle: String,
    pub year: i32,
    pub name: String,
    #[serde(default = "default_true")]
    pub pcss_import: bool,
}

/// Who may use the API. With no owners configured the API serves whoever reaches it (local
/// development, or a deployment whose sign-in gate keeps its own list). With owners, every
/// `/v1` request must carry the gate's verified email, and it is served only for an owner or
/// an address in `invitations`; owners manage that list.
#[derive(Debug, Deserialize, Clone, Default)]
pub struct AccessSettings {
    /// Email addresses that always have access and may invite others.
    #[serde(default)]
    pub owners: Vec<String>,
    /// Local development only: act as this address when a request carries no email (there is
    /// no sign-in gate in front of a local server). Never set this in a deployment.
    #[serde(default)]
    pub dev_email: Option<String>,
}

fn default_true() -> bool { true }

fn default_database_url() -> String {
    "sqlite://content.sqlite3".to_string()
}

#[derive(Debug, Deserialize, Clone)]
#[allow(unused)]
pub struct Settings {
    #[serde(default)]
    pub debug: bool,
    pub importer: VehicleImporterSettings,
    #[serde(default = "default_database_url")]
    pub database_url: String,
    pub vehicle: Vec<Vehicle>,
    pub api: ApiSettings,
    #[serde(default)]
    pub access: AccessSettings,
}

impl Settings {
    pub fn new() -> anyhow::Result<Self, ConfigError> {
        let s = Config::builder()
            .add_source(config::File::with_name("config"))
            .add_source(config::Environment::with_prefix("WORKBOOK"))
            .build()?;
        s.try_deserialize()
    }
}