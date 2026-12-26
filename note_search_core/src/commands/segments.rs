use crate::database_service::with_relaxed_fallback;
use crate::DatabaseService;
use crate::commands::args::SegmentSearchArgs;
use crate::commands::search::{parse_comma_separated, parse_key_value_pairs};
use crate::query_parser::parse_query;
use crate::search_criteria::{SearchCriteria, SortOrder};

use std::collections::HashSet;
use std::env;
use std::process;

pub fn handle_segments_search(args: &SegmentSearchArgs, database: &str, sources: &[String]) {
    let mut criteria = build_segment_criteria(args, database);

    if criteria.absolute_path {
        let note_dir = env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| ".".to_string());
        criteria.note_dir = note_dir.clone();
        criteria.base_path = note_dir;
    }

    let database_service = DatabaseService::new(&criteria.database_path)
        .with_sources(sources)
        .with_types(&args.types);

    match with_relaxed_fallback(&criteria, |c| database_service.search_segments(c)) {
        Ok((results, relaxed)) => {
            if relaxed {
                eprintln!("No segments contain all the words; showing segments that match any of them.");
            }
            if results.is_empty() {
                println!("No matching segments found.");
            } else if criteria.list_only {
                // When listing, show each file only once
                let mut seen_files: HashSet<String> = HashSet::new();
                for result in results {
                    if seen_files.insert(result.filename.clone()) {
                        println!(
                            "{}",
                            result.formatted_string(
                                &criteria.output_format,
                                criteria.absolute_path,
                                &criteria.base_path
                            )
                        );
                    }
                }
            } else {
                for result in results {
                    println!(
                        "{}",
                        result.formatted_string(
                            &criteria.output_format,
                            criteria.absolute_path,
                            &criteria.base_path
                        )
                    );
                }
            }
        }
        Err(e) => {
            eprintln!("Database error: {}", e);
            process::exit(1);
        }
    }
}

pub fn build_segment_criteria(args: &SegmentSearchArgs, database: &str) -> SearchCriteria {
    let mut criteria = SearchCriteria {
        database_path: database.to_string(),
        output_format: args.format.clone(),
        list_only: args.list,
        absolute_path: args.absolute_path,
        ..Default::default()
    };

    // If --query is provided, parse it and use it instead of the individual
    // --tags/--links/--text flags. --sort still applies on top of it.
    if let Some(query_str) = &args.query {
        match parse_query(query_str) {
            Ok(expr) => {
                criteria.query_expr = Some(expr);
            }
            Err(e) => {
                eprintln!("Error parsing query: {}", e);
                process::exit(1);
            }
        }
    } else {
        if let Some(tags_str) = &args.tags {
            criteria.tags = parse_comma_separated(tags_str);
        }

        if let Some(links_str) = &args.links {
            criteria.links = parse_comma_separated(links_str);
        }

        criteria.text = args.text.clone();
        if let Some(attrs_str) = &args.attributes {
            criteria.attributes = parse_key_value_pairs(attrs_str);
        }
    }

    if let Some(sort_str) = &args.sort {
        criteria.sort_order = parse_segment_sort_order(sort_str);
    }

    criteria
}

pub fn parse_segment_sort_order(input: &str) -> Option<SortOrder> {
    let input = input.trim().to_lowercase();

    match input.as_str() {
        "filename" => Some(SortOrder::Filename),
        "modified" => Some(SortOrder::Modified),
        "text" => Some(SortOrder::Text),
        _ => {
            eprintln!(
                "Warning: Unknown sort order '{}'. Use 'filename', 'modified', or 'text'.",
                input
            );
            None
        }
    }
}
