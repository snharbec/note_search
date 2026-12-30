use chrono::Local;
use std::fs;
use std::path::{Path, PathBuf};

pub fn create_note(
    note_type: &str,
    text: &str,
    note_dir: &Path,
    timestamp: bool,
    as_todo: bool,
) -> Result<PathBuf, String> {
    let machine = crate::machines::machine_name()?;
    create_note_on(machine.as_deref(), note_type, text, note_dir, timestamp, as_todo)
}

fn create_note_on(
    machine: Option<&str>,
    note_type: &str,
    text: &str,
    note_dir: &Path,
    timestamp: bool,
    as_todo: bool,
) -> Result<PathBuf, String> {
    if note_type != "daily" {
        return Err(format!("Unsupported note type: {}", note_type));
    }

    let now = Local::now();
    let year = now.format("%Y").to_string();
    let month_short = now.format("%b").to_string(); // e.g., Jun
    let date_str = now.format("%Y-%m-%d").to_string();
    let filename = crate::machines::day_file_name(&date_str, machine);
    let note_path = note_dir
        .join("daily")
        .join(&year)
        .join(&month_short)
        .join(&filename);

    if !note_path.exists() {
        let content = render_template("daily", note_dir, &now, &date_str)?;
        fs::create_dir_all(note_path.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&note_path, content).map_err(|e| e.to_string())?;
    }

    let existing = fs::read_to_string(&note_path).map_err(|e| e.to_string())?;
    let updated = append_to_yournal(&existing, text, timestamp, as_todo, &now);

    fs::write(&note_path, updated).map_err(|e| e.to_string())?;

    Ok(note_path)
}

fn render_template(
    template_name: &str,
    note_dir: &Path,
    now: &chrono::DateTime<Local>,
    title: &str,
) -> Result<String, String> {
    // Look for template in the library directory first
    if let Ok(home_dir) = std::env::var("HOME") {
        let lib_template_path = Path::new(&home_dir)
            .join(".local/share/note_search/templates")
            .join(format!("{}.md", template_name));
        if lib_template_path.exists() {
            let template = fs::read_to_string(&lib_template_path).map_err(|e| e.to_string())?;
            return Ok(replace_placeholders(&template, now, title));
        }
    }

    // Look for template in the note directory ($NOTE_SEARCH_DIR/templates/)
    let note_dir_template_path = note_dir
        .join("templates")
        .join(format!("{}.md", template_name));
    if note_dir_template_path.exists() {
        let template = fs::read_to_string(&note_dir_template_path).map_err(|e| e.to_string())?;
        return Ok(replace_placeholders(&template, now, title));
    }

    Err(format!(
        "Template not found: {}",
        format!("{}.md", template_name)
    ))
}

fn replace_placeholders(template: &str, now: &chrono::DateTime<Local>, title: &str) -> String {
    let today = now.date_naive();
    template
        .replace("{{date}}", &now.format("%Y-%m-%d").to_string())
        .replace("{{today}}", &now.format("%Y-%m-%d").to_string())
        .replace("{{time}}", &now.format("%H:%M").to_string())
        .replace("{{date_human}}", &now.format("%A, %B %d, %Y").to_string())
        .replace(
            "{{tomorrow}}",
            &(today + chrono::Duration::days(1))
                .format("%Y-%m-%d")
                .to_string(),
        )
        .replace(
            "{{yesterday}}",
            &(today - chrono::Duration::days(1))
                .format("%Y-%m-%d")
                .to_string(),
        )
        .replace(
            "{{lastweek}}",
            &(today - chrono::Duration::days(7))
                .format("%Y-%m-%d")
                .to_string(),
        )
        .replace(
            "{{nextweek}}",
            &(today + chrono::Duration::days(7))
                .format("%Y-%m-%d")
                .to_string(),
        )
        .replace("{{title}}", title)
}

fn append_to_yournal(
    content: &str,
    text: &str,
    timestamp: bool,
    as_todo: bool,
    now: &chrono::DateTime<Local>,
) -> String {
    let heading = "## Yournal";

    let prefix = if timestamp {
        format!("[{}] ", now.format("%H:%M"))
    } else {
        String::new()
    };

    let body = if as_todo {
        let due_date = now.format("%Y-%m-%d").to_string();
        format!("- [ ] {}{} due: {}", prefix, text, due_date)
    } else if text.starts_with('#') {
        // A heading must start at column 0 to be recognized as one - a
        // leading "- " would turn it into a list item instead.
        format!("{}{}", prefix, text)
    } else {
        format!("- {}{}", prefix, text)
    };

    // Check if the exact entry already exists
    let existing_lines: Vec<&str> = content.lines().collect();
    if existing_lines.contains(&body.as_str()) {
        return content.to_string();
    }

    if let Some(idx) = content.find(heading) {
        let after_heading_idx = idx + heading.len();
        let (before, rest) = content.split_at(after_heading_idx);
        let rest = rest.trim_start_matches('\n');
        let mut new_content = String::from(before);
        new_content.push('\n');
        new_content.push_str(&body);
        new_content.push_str("\n\n");
        if !rest.is_empty() {
            new_content.push_str(rest);
        }
        new_content
    } else {
        let mut new_content = content.trim_end().to_string();
        new_content.push_str("\n\n## Yournal\n");
        new_content.push_str(&body);
        new_content.push_str("\n\n");
        new_content
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn test_render_template_daily() {
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        // Template is searched in the note directory
        let result = render_template("nonexistent", Path::new("."), &now, "2026-05-19");
        assert!(result.is_err());
    }

    #[test]
    fn test_daily_note_of_a_machine() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("templates")).unwrap();
        fs::write(dir.path().join("templates/daily.md"), "# {{title}}\n").unwrap();
        let name = |machine| {
            let path = create_note_on(machine, "daily", "x", dir.path(), false, false).unwrap();
            path.file_name().unwrap().to_string_lossy().to_string()
        };
        let own = name(Some("laptop"));
        assert!(own.ends_with("-laptop.md"), "{own}");
        assert_eq!(name(None), own.replace("-laptop", ""));
    }

    #[test]
    fn test_replace_placeholders_today() {
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let result = replace_placeholders("{{today}}", &now, "title");
        assert_eq!(result, "2026-05-19");
    }

    #[test]
    fn test_replace_placeholders_date_relative() {
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let template = "{{tomorrow}} {{yesterday}} {{lastweek}} {{nextweek}} {{title}}";
        let result = replace_placeholders(template, &now, "2026-05-19");
        assert_eq!(
            result,
            "2026-05-20 2026-05-18 2026-05-12 2026-05-26 2026-05-19"
        );
    }

    #[test]
    fn test_replace_placeholders_title_uses_given_value() {
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let result = replace_placeholders("# {{title}}", &now, "my-custom-title");
        assert_eq!(result, "# my-custom-title");
    }

    #[test]
    fn test_replace_placeholders_month_boundary() {
        // `{{tomorrow}}`/`{{nextweek}}` must roll over into the next
        // month/year correctly, not just add digits to the day.
        let now = Local.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();
        let result = replace_placeholders("{{tomorrow}} {{nextweek}}", &now, "2026-12-31");
        assert_eq!(result, "2027-01-01 2027-01-07");
    }

    #[test]
    fn test_append_to_yournal_existing_heading() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "My new entry", false, false, &now);
        assert!(updated.contains("## Yournal\n- My new entry"));
    }

    #[test]
    fn test_append_to_yournal_missing_heading() {
        let content = "---\ntype: daily\n---\n\n# Title\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "My new entry", false, false, &now);
        assert!(updated.contains("## Yournal\n- My new entry"));
    }

    #[test]
    fn test_append_to_yournal_ends_with_blank_line() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "My new entry", false, false, &now);
        assert_eq!(
            updated,
            "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n- My new entry\n\n"
        );
    }

    #[test]
    fn test_append_to_yournal_separates_entries_with_blank_line() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n- First entry\n\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "Second entry", false, false, &now);
        assert_eq!(
            updated,
            "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n- Second entry\n\n- First entry\n\n"
        );
    }

    #[test]
    fn test_append_to_yournal_with_existing_entries() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n- First entry\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "Second entry", false, false, &now);
        assert!(updated.contains("- First entry"));
        assert!(updated.contains("- Second entry"));
    }

    #[test]
    fn test_append_to_yournal_duplicate_entry() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n- Existing entry\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "Existing entry", false, false, &now);
        assert_eq!(updated, content);
        // Make sure the entry wasn't duplicated
        let count = updated.matches("- Existing entry").count();
        assert_eq!(count, 1);
    }

    #[test]
    fn test_append_to_yournal_with_timestamp() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "Timestamped entry", true, false, &now);
        assert!(updated.contains("- [15:11] Timestamped entry"));
    }

    #[test]
    fn test_append_to_yournal_as_todo() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "Todo entry", false, true, &now);
        assert!(updated.contains("- [ ] Todo entry due: 2026-05-19"));
    }

    #[test]
    fn test_append_to_yournal_heading_no_leading_dash() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "# New Section", false, false, &now);
        assert!(updated.contains("## Yournal\n# New Section"));
        assert!(!updated.contains("- # New Section"));
    }

    #[test]
    fn test_append_to_yournal_heading_still_gets_todo_marker_when_requested() {
        // Explicit --todo takes priority: a todo is a list item by
        // definition, so it still gets its "- [ ]" marker even if the
        // text happens to start with '#'.
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "#urgent follow up", false, true, &now);
        assert!(updated.contains("- [ ] #urgent follow up due: 2026-05-19"));
    }

    #[test]
    fn test_append_to_yournal_as_todo_with_timestamp() {
        let content = "---\ntype: daily\n---\n\n# Title\n\n## Yournal\n";
        let now = Local.with_ymd_and_hms(2026, 5, 19, 15, 11, 0).unwrap();
        let updated = append_to_yournal(content, "Todo with time", true, true, &now);
        assert!(updated.contains("- [ ] [15:11] Todo with time due: 2026-05-19"));
    }
}
