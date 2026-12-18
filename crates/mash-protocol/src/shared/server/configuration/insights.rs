//! Saved report storage configuration.
use super::Configuration;
use crate::AppError;

impl Configuration {
    /// An explicitly configured existing reports root; no filesystem changes.
    pub fn insights_reports_dir(&self) -> Result<Option<&std::path::Path>, AppError> {
        match self.insights_reports_dir.as_deref() {
            Some(path) if !path.is_absolute() => Err(AppError::configuration(
                "insights_reports_dir must be an absolute path",
            )),
            path => Ok(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(extra: &str) -> Configuration {
        toml::from_str(&format!(
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n{extra}"
        ))
        .unwrap()
    }

    #[test]
    fn reports_root_is_explicit_absolute_and_independent_of_python() {
        assert_eq!(parsed("").insights_reports_dir().unwrap(), None);
        let directory = std::env::temp_dir().join("mash-existing-reports");
        let encoded = toml::Value::String(directory.to_str().unwrap().to_owned());
        let config = parsed(&format!("insights_reports_dir={encoded}"));
        assert_eq!(
            config.insights_reports_dir().unwrap(),
            Some(directory.as_path())
        );
        for value in ["", "reports", "~/reports", "./reports"] {
            let config = parsed(&format!("insights_reports_dir='{value}'"));
            assert!(config.insights_reports_dir().is_err());
        }
        assert!(toml::from_str::<Configuration>(
            "version=1\ndatabase_url_env='DB'\nanalytics_database_url_env='READ'\nnodes=[]\ninsights_reports_dir=12"
        ).is_err());
    }
}
