use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;

pub struct MappingConfig {
    pub mappings: HashMap<String, String>,
    /// `[Tags]` section: tag spelling -> canonical tag (`meetings=meeting`),
    /// so searching either finds both.
    pub tag_aliases: HashMap<String, String>,
}

/// Serializes tests that set/unset `NOTE_SEARCH_CONFIG` - the env var is
/// process-wide and tests run in parallel.
#[cfg(test)]
pub(crate) static CONFIG_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn config_path() -> std::path::PathBuf {
    match env::var("NOTE_SEARCH_CONFIG") {
        Ok(p) => Path::new(&p).to_path_buf(),
        Err(_) => {
            let home_dir = env::var("HOME").unwrap_or_else(|_| ".".to_string());
            Path::new(&home_dir).join(".config/note_search/config")
        }
    }
}

/// Minimum word count for a JIRA-note segment to be kept as its own
/// segment (short segments are folded away as noise). Configurable via
/// `[Segments] min_word_count` in the note_search config file; defaults to 20.
pub fn jira_segment_min_words() -> usize {
    const DEFAULT: usize = 20;
    let config_path = config_path();

    if config_path.exists() {
        if let Ok(content) = fs::read_to_string(&config_path) {
            let mut current_section = String::new();
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    current_section = trimmed[1..trimmed.len() - 1].to_string();
                } else if current_section == "Segments" && trimmed.contains('=') {
                    let parts: Vec<&str> = trimmed.splitn(2, '=').collect();
                    if parts.len() == 2 && parts[0].trim() == "min_word_count" {
                        if let Ok(n) = parts[1].trim().parse::<usize>() {
                            return n;
                        }
                    }
                }
            }
        }
    }

    DEFAULT
}

impl MappingConfig {
    pub fn load() -> Self {
        let config_path = config_path();

        let mut mappings = HashMap::new();
        let mut tag_aliases = HashMap::new();

        if config_path.exists() {
            if let Ok(content) = fs::read_to_string(&config_path) {
                let mut current_section = String::new();
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with('[') && trimmed.ends_with(']') {
                        current_section = trimmed[1..trimmed.len() - 1].to_string();
                    } else if let Some((key, value)) = trimmed.split_once('=') {
                        match current_section.as_str() {
                            "Mapping" => {
                                mappings.insert(key.trim().to_string(), value.trim().to_string());
                            }
                            // `#` optional on either side; lines starting with `;` are comments.
                            "Tags" if !trimmed.starts_with(';') => {
                                tag_aliases.insert(
                                    key.trim().trim_start_matches('#').to_string(),
                                    value.trim().trim_start_matches('#').to_string(),
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        Self {
            mappings,
            tag_aliases,
        }
    }

    pub fn get(&self, key: &str) -> String {
        self.mappings
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    pub fn apply_to_attributes(&self, attributes: &mut HashMap<String, serde_json::Value>) {
        let keys: Vec<String> = attributes.keys().cloned().collect();
        let mut to_merge: Vec<(String, serde_json::Value)> = Vec::new();

        for key in keys {
            if let Some(target) = self.mappings.get(&key) {
                if target != &key {
                    if let Some(val) = attributes.remove(&key) {
                        to_merge.push((target.clone(), val));
                    }
                }
            }
        }

        for (target, val) in to_merge {
            let entry = attributes
                .entry(target.clone())
                .or_insert(serde_json::Value::Array(Vec::new()));

            if !entry.is_array() {
                let old_val = entry.clone();
                *entry = serde_json::Value::Array(vec![old_val]);
            }

            if let Some(arr) = entry.as_array_mut() {
                match val {
                    serde_json::Value::Array(items) => {
                        for item in items {
                            if !arr.contains(&item) {
                                arr.push(item);
                            }
                        }
                    }
                    single => {
                        if !arr.contains(&single) {
                            arr.push(single);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn test_mapping_config_load() {
        // Just verifies that load() doesn't panic and returns a valid struct
        let config = MappingConfig::load();
        // We don't assert specific values since they depend on the user's actual config
        assert!(config.mappings.len() >= 0);
    }

    #[test]
    fn test_mapping_get_existing() {
        let mut config = MappingConfig {
            tag_aliases: HashMap::new(),
            mappings: HashMap::new(),
        };
        config
            .mappings
            .insert("participant".to_string(), "people".to_string());
        assert_eq!(config.get("participant"), "people");
    }

    #[test]
    fn test_mapping_get_unknown() {
        let config = MappingConfig {
            tag_aliases: HashMap::new(),
            mappings: HashMap::new(),
        };
        assert_eq!(config.get("unknown"), "unknown");
    }

    #[test]
    fn test_apply_to_attributes_simple() {
        let mut config = MappingConfig {
            tag_aliases: HashMap::new(),
            mappings: HashMap::new(),
        };
        config
            .mappings
            .insert("participant".to_string(), "people".to_string());

        let mut attrs = HashMap::new();
        attrs.insert("participant".to_string(), serde_json::json!("Alice"));

        config.apply_to_attributes(&mut attrs);

        assert!(!attrs.contains_key("participant"));
        assert_eq!(attrs.get("people"), Some(&serde_json::json!(["Alice"])));
    }

    #[test]
    fn test_apply_to_attributes_array_merge() {
        let mut config = MappingConfig {
            tag_aliases: HashMap::new(),
            mappings: HashMap::new(),
        };
        config
            .mappings
            .insert("participant".to_string(), "people".to_string());
        config
            .mappings
            .insert("participants".to_string(), "people".to_string());

        let mut attrs = HashMap::new();
        attrs.insert("participant".to_string(), serde_json::json!("Alice"));
        attrs.insert(
            "participants".to_string(),
            serde_json::json!(["Bob", "Charlie"]),
        );
        attrs.insert("people".to_string(), serde_json::json!("Dave"));

        config.apply_to_attributes(&mut attrs);

        assert!(!attrs.contains_key("participant"));
        assert!(!attrs.contains_key("participants"));

        let people = attrs.get("people").unwrap();
        let arr = people.as_array().unwrap();
        assert_eq!(arr.len(), 4);
        assert!(arr.contains(&serde_json::json!("Alice")));
        assert!(arr.contains(&serde_json::json!("Bob")));
        assert!(arr.contains(&serde_json::json!("Charlie")));
        assert!(arr.contains(&serde_json::json!("Dave")));
    }

    #[test]
    fn test_load_from_temp_config() {
        let _env = crate::commands::mapping::CONFIG_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join("config");
        let mut file = fs::File::create(&config_path).unwrap();
        writeln!(file, "[Mapping]").unwrap();
        writeln!(file, "foo=bar").unwrap();
        writeln!(file, "baz=qux").unwrap();
        writeln!(file, "[Tags]").unwrap();
        writeln!(file, "#meetings = #meeting").unwrap();
        writeln!(file, "; old=ignored").unwrap();
        drop(file);

        env::set_var("NOTE_SEARCH_CONFIG", config_path.to_str().unwrap());
        let config = MappingConfig::load();

        assert_eq!(config.get("foo"), "bar");
        assert_eq!(config.get("baz"), "qux");
        assert_eq!(config.tag_aliases.get("meetings").map(String::as_str), Some("meeting"));
        assert_eq!(config.tag_aliases.len(), 1);
        assert!(!config.mappings.contains_key("meetings"));

        env::remove_var("NOTE_SEARCH_CONFIG");
    }

    #[test]
    fn test_jira_segment_min_words_default() {
        let _env = crate::commands::mapping::CONFIG_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        env::remove_var("NOTE_SEARCH_CONFIG");
        assert_eq!(jira_segment_min_words(), 20);
    }

    #[test]
    fn test_jira_segment_min_words_from_config() {
        let _env = crate::commands::mapping::CONFIG_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp_dir = TempDir::new().unwrap();
        let config_path = temp_dir.path().join("config");
        let mut file = fs::File::create(&config_path).unwrap();
        writeln!(file, "[Segments]").unwrap();
        writeln!(file, "min_word_count=5").unwrap();
        drop(file);

        env::set_var("NOTE_SEARCH_CONFIG", config_path.to_str().unwrap());
        assert_eq!(jira_segment_min_words(), 5);

        env::remove_var("NOTE_SEARCH_CONFIG");
    }
}
