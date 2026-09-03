use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub app_data: PathBuf,
    pub db_path: PathBuf,
    pub config_path: PathBuf,
    pub default_staging: PathBuf,
    pub previews: PathBuf,
    pub resource_dir: PathBuf,
}

impl AppPaths {
    pub fn new(app_data: PathBuf, resource_dir: PathBuf) -> anyhow::Result<Self> {
        fs::create_dir_all(&app_data)?;
        let default_staging = app_data.join("staging");
        fs::create_dir_all(&default_staging)?;
        let previews = app_data.join("previews");
        fs::create_dir_all(&previews)?;
        Ok(Self {
            db_path: app_data.join("lemg-records.db"),
            config_path: app_data.join("config.json"),
            default_staging,
            previews,
            app_data,
            resource_dir,
        })
    }

    pub fn staging_root(&self, configured: &Option<String>) -> PathBuf {
        configured
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.default_staging.clone())
    }
}
