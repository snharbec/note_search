use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use note_search::commands::args::{CommonSearchArgs, SegmentSearchArgs, TodoSearchArgs};
use note_search::sources::{self, Source};
use std::env;
use std::net::SocketAddr;
use std::path::Path;
use std::process;

#[derive(Parser)]
#[command(name = "note_search")]
#[command(version = "1.0.0")]
#[command(about = "A tool to search for and import todo entries from markdown files")]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Specify the database file to use (overrides NOTE_SEARCH_DATABASE env var)
    #[arg(
        short = 'd',
        long = "database",
        default_value = "./note.sqlite",
        global = true
    )]
    database: String,

    /// Use only these data sources (comma-separated names, see `sources`).
    ///
    /// Searches cover all sources but mail by default. For commands that write notes,
    /// this is the source to write to (default: NOTE_SEARCH_DIR).
    #[arg(
        long = "source",
        value_name = "NAME,...",
        value_delimiter = ',',
        global = true
    )]
    sources: Vec<String>,
}

#[derive(Subcommand)]

enum Commands {
    /// Search for todo entries in the database
    Todos(TodoSearchArgs),

    /// Search for notes (documents) in the database
    Notes(CommonSearchArgs),

    /// Search for segments (header-anchored sections) in the database
    Segments(SegmentSearchArgs),

    /// Search segments by meaning: embed a phrase and rank segments by
    /// cosine similarity against their stored embedding
    Similar {
        /// Phrase to search for
        #[arg(value_name = "PHRASE")]
        phrase: String,

        /// Restrict to segments with specified tags (all must match)
        #[arg(long = "tags")]
        tags: Option<String>,

        /// Restrict to segments with specified links (all must match)
        #[arg(long = "links")]
        links: Option<String>,

        /// Only results of these types (comma-separated; frontmatter `type`)
        #[arg(long = "type", value_name = "TYPE,...", value_delimiter = ',')]
        types: Vec<String>,

        /// Maximum number of results (default: 10)
        #[arg(long = "limit", default_value = "10")]
        limit: usize,

        /// Configure output format string
        #[arg(long = "format")]
        format: Option<String>,

        /// Output absolute paths instead of relative paths
        #[arg(long = "absolute-path")]
        absolute_path: bool,
    },

    /// Search segments by keyword relevance and (with EMBEDDING_MODEL) by
    /// meaning, merged into one ranked list
    Search {
        /// Words or phrase to search for
        #[arg(value_name = "PHRASE")]
        phrase: String,

        /// Restrict to segments with specified tags (all must match)
        #[arg(long = "tags")]
        tags: Option<String>,

        /// Restrict to segments with specified links (all must match)
        #[arg(long = "links")]
        links: Option<String>,

        /// Only results of these types (comma-separated; frontmatter `type`)
        #[arg(long = "type", value_name = "TYPE,...", value_delimiter = ',')]
        types: Vec<String>,

        /// Only sections of notes that match this query, in the syntax of `notes --query`
        #[arg(long = "filter", value_name = "QUERY")]
        filter: Option<String>,

        /// Maximum number of results (default: 10)
        #[arg(long = "limit", default_value = "10")]
        limit: usize,

        /// Configure output format string
        #[arg(long = "format")]
        format: Option<String>,

        /// Output absolute paths instead of relative paths
        #[arg(long = "absolute-path")]
        absolute_path: bool,
    },

    /// List notes that no other note links to
    Orphans {
        /// Only notes that also have no tags
        #[arg(long = "untagged")]
        untagged: bool,

        /// Output absolute paths instead of relative paths
        #[arg(long = "absolute-path")]
        absolute_path: bool,
    },

    /// List the data sources: name, directory and number of indexed notes
    Sources,

    /// Print this computer's name for daily notes ([Machine] in the config file)
    Machine,

    /// List the copies Syncthing made of files changed on two computers,
    /// each with the file it is a copy of
    Conflicts,

    /// Import the markdown files, documents and images of all data sources into the database
    Import {
        /// Import only this directory instead of the configured data sources
        #[arg(short, long)]
        input: Option<String>,

        /// Output database path (defaults to the database specified with -d)
        #[arg(short, long)]
        output: Option<String>,

        /// Watch mode: continuously monitor directory for changes
        #[arg(long = "watch")]
        watch: bool,

        /// Watch interval in seconds (default: 60)
        #[arg(long = "interval", default_value = "60")]
        interval: u64,

        /// Also create browser history note after import
        #[arg(long = "browser-history")]
        browser_history: bool,

        /// Browser history interval in seconds when in watch mode (default: 8h)
        #[arg(long = "browser-history-interval", default_value = "28800")]
        browser_history_interval: u64,

        /// Show a progress bar with percentage of documents imported
        #[arg(long = "progress")]
        progress: bool,
    },

    /// Clear all data from the database
    Clear {
        /// Confirm clearing without interactive prompt
        #[arg(long = "yes")]
        yes: bool,
    },

    /// List unique values for a specific field from the database
    Values {
        /// Field to list values for (priority, due_date, link, tag, attr:ATTRIBUTE)
        #[arg(value_name = "FIELD")]
        field: String,
    },

    /// List all known attribute names from the database
    Attributes,

    /// List documents that link to a given markdown file
    Backlinks {
        /// Filename to find backlinks for
        #[arg(value_name = "FILENAME")]
        filename: String,

        /// Output as markdown links
        #[arg(long = "markdown")]
        markdown: bool,

        /// Output the linking sections (JSON: filename, start_line, end_line, breadcrumb, text)
        #[arg(long = "blocks", conflicts_with = "markdown")]
        blocks: bool,
    },

    /// List all note names (filenames without path and extension)
    ListNames,

    /// Display all information for a given document
    Info {
        /// Filename of the document
        #[arg(value_name = "FILENAME")]
        filename: String,
    },

    /// Export a note to a standalone HTML file with a predefined stylesheet
    Export {
        /// Filename of the note
        #[arg(value_name = "FILENAME")]
        filename: String,

        /// Output HTML file path (defaults to <note-stem>.html in the current directory)
        #[arg(short, long)]
        output: Option<String>,

        /// Path to a custom CSS file to use instead of the built-in stylesheet
        #[arg(long = "stylesheet")]
        stylesheet: Option<String>,
    },

    /// Generate an agenda view of projects and their open todos
    Agenda {
        #[command(flatten)]
        common: CommonSearchArgs,

        /// Search for todos with the specified priority
        #[arg(long = "priority")]
        priority: Option<String>,

        /// Search for todos due on or before the specified date (YYYYMMDD or YYYY-MM-DD)
        #[arg(long = "due-date")]
        due_date: Option<String>,

        /// Search for todos due on the specified date (YYYYMMDD or YYYY-MM-DD)
        #[arg(long = "due-date-eq")]
        due_date_eq: Option<String>,

        /// Search for todos due on or after the specified date (YYYYMMDD or YYYY-MM-DD)
        #[arg(long = "due-date-gt")]
        due_date_gt: Option<String>,

        /// Search for open todos only
        #[arg(long = "open")]
        open: bool,

        /// Search for closed todos only
        #[arg(long = "closed")]
        closed: bool,

        /// Specific note to generate agenda for
        #[arg(value_name = "NOTE")]
        note: Option<String>,

        /// Show todos related to projects (type = project) [default]
        #[arg(short = 'P', long = "projects")]
        projects: bool,

        /// Show todos related to departments (type = department)
        #[arg(short = 'D', long = "departments")]
        departments: bool,

        /// Show todos related to persons (type = person)
        #[arg(short = 'E', long = "persons")]
        persons: bool,

        /// Show todos related to companies (type = company)
        #[arg(short = 'C', long = "companies")]
        companies: bool,

        /// Hide the summary section in agenda output
        #[arg(long = "no-summary")]
        no_summary: bool,
    },

    /// Convert a web page or document to a markdown note
    Convert {
        /// URL or file path to convert
        #[arg(value_name = "SOURCE")]
        source: String,

        /// Output directory (defaults to NOTE_SEARCH_DIR)
        #[arg(short = 'o', long = "output")]
        output: Option<String>,

        /// For PDFs, transcribe pages with a local vision-language model
        /// (Ollama, minicpm-v by default - see OLLAMA_VISION_MODEL) instead of
        /// plain text extraction. Requires poppler's pdftoppm on PATH.
        #[arg(long = "vision")]
        vision: bool,
    },

    /// Re-run document conversion for every already-converted document note,
    /// overwriting its body in place (frontmatter is left untouched)
    Reconvert {
        /// Directory to scan for converted notes (overrides NOTE_SEARCH_DIR env var)
        #[arg(short, long)]
        input: Option<String>,

        /// For PDF sources, transcribe pages with a local vision-language
        /// model instead of plain text extraction (see `convert --vision`)
        #[arg(long = "vision")]
        vision: bool,
    },

    /// Link project and person names in notes to their wiki links
    Linker {
        /// Subdirectory within the note root directory to process
        #[arg(value_name = "SUBDIR")]
        subdir: String,
    },

    /// Import JIRA issues as markdown notes
    Jira {
        /// JQL query to filter issues (defaults to issues assigned to current user)
        #[arg(value_name = "JQL")]
        jql: Option<String>,

        /// Output directory (defaults to NOTE_SEARCH_DIR)
        #[arg(short = 'o', long = "output")]
        output: Option<String>,
    },

    /// Fetch a single JIRA issue as markdown (outputs to stdout)
    JiraIssue {
        /// Issue key to fetch (e.g., PROJ-123)
        #[arg(value_name = "ISSUE_KEY")]
        issue_key: String,

        /// Output directory for saving the issue
        #[arg(short = 'o', long = "output")]
        output: Option<String>,

        /// Print to stdout instead of saving to file
        #[arg(short = 'p', long = "print")]
        print: bool,
    },

    /// Import browser history from Safari, Vivaldi, and Firefox
    BrowserHistory {
        /// Date to fetch history for (YYYY-MM-DD format, defaults to today)
        #[arg(value_name = "DATE")]
        date: Option<String>,

        /// Number of days to include in the history (defaults to 1)
        #[arg(short = 'n', long = "days", default_value = "1")]
        days: i64,

        /// Output directory for the note (defaults to NOTE_SEARCH_DIR/web/)
        #[arg(short = 'o', long = "note-dir")]
        note_dir: Option<String>,

        /// Use last timestamp from previous run (overrides --days)
        #[arg(short = 't', long = "use-timestamp")]
        use_timestamp: bool,
    },

    /// Web server
    Web {
        /// Port to serve on
        #[arg(short, long, default_value = "3000")]
        port: u16,

        /// Address to listen on; 127.0.0.1 allows only this computer
        #[arg(long, value_name = "IP", default_value = "0.0.0.0")]
        host: std::net::IpAddr,

        /// Watch mode: continuously monitor directory for changes
        #[arg(long = "watch")]
        watch: bool,
    },

    /// Create a new note
    CreateNote {
        /// Type of the note (e.g. daily)
        #[arg(short = 't', long = "type")]
        note_type: String,

        /// Text to append to the note
        #[arg(value_name = "TEXT")]
        text: String,

        /// Prepend a timestamp to the line
        #[arg(short = 'T', long = "timestamp")]
        timestamp: bool,

        /// Add as a todo entry
        #[arg(short = 'x', long = "todo")]
        todo: bool,
    },

    /// Generate a shell completion script and print it to stdout
    ///
    /// Use with: eval "$(note_search completions <shell>)"
    /// Supported shells: bash, zsh, fish, elvish, powershell
    Completions {
        /// Shell to generate completions for
        #[arg(value_name = "SHELL")]
        shell: String,
    },
}

fn fail(message: &str) -> ! {
    eprintln!("Error: {}", message);
    process::exit(1);
}

/// The sources named in `selected`, or all of them when it is empty.
fn pick(sources: &[Source], selected: &[String]) -> Vec<Source> {
    sources
        .iter()
        .filter(|s| selected.is_empty() || selected.contains(&s.name))
        .cloned()
        .collect()
}

/// Whether `--source` sends new notes somewhere other than NOTE_SEARCH_DIR.
fn writes_to_extra_source(selected: &[String]) -> bool {
    selected.iter().any(|name| name != sources::DEFAULT_SOURCE)
}

/// Directory a command works in: the one given explicitly, else that of the
/// `--source`, else NOTE_SEARCH_DIR.
fn write_dir(explicit: Option<&String>, sources: &[Source], selected: &[String]) -> String {
    if let Some(dir) = explicit {
        return dir.clone();
    }
    match selected {
        [] => env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| {
            fail(
                "No directory specified.\n\
                 Pass one as an option, use --source <NAME> or set NOTE_SEARCH_DIR environment variable.",
            )
        }),
        [_] => pick(sources, selected)[0].dir.to_string_lossy().to_string(),
        _ => fail("This command writes notes, so --source takes a single name."),
    }
}

fn main() {
    let cli = Cli::parse();

    let database = if cli.database != "./note.sqlite" {
        cli.database.clone()
    } else {
        env::var("NOTE_SEARCH_DATABASE").unwrap_or_else(|_| cli.database.clone())
    };

    // `clear` may name a source that is no longer configured, and completions
    // must work whatever the config looks like.
    let sources = match sources::configured() {
        Ok(sources) => sources,
        Err(_) if matches!(cli.command, Commands::Completions { .. }) => Vec::new(),
        Err(e) => fail(&e),
    };
    let selected: &[String] = &cli.sources;
    if !matches!(cli.command, Commands::Clear { .. }) {
        for name in selected {
            if !sources.iter().any(|s| s.name == *name) {
                let known: Vec<&str> = sources.iter().map(|s| s.name.as_str()).collect();
                fail(&format!(
                    "Unknown data source '{}'. Known sources: {}",
                    name,
                    known.join(", ")
                ));
            }
        }
    }

    match &cli.command {
        Commands::Todos(args) => {
            note_search::commands::search::handle_todos_search(args, &database, selected);
        }
        Commands::Notes(args) => {
            note_search::commands::search::handle_notes_search(args, &database, selected);
        }
        Commands::Segments(args) => {
            note_search::commands::segments::handle_segments_search(args, &database, selected);
        }
        Commands::Similar {
            phrase,
            tags,
            links,
            types,
            limit,
            format,
            absolute_path,
        } => {
            note_search::commands::similar::handle_similar_search(
                phrase,
                tags,
                links,
                types,
                *limit,
                format,
                *absolute_path,
                &database,
                selected,
            );
        }
        Commands::Search {
            phrase,
            tags,
            links,
            types,
            filter,
            limit,
            format,
            absolute_path,
        } => {
            note_search::commands::hybrid::handle_hybrid_search(
                phrase,
                tags,
                links,
                types,
                filter.as_deref(),
                *limit,
                format,
                *absolute_path,
                &database,
                selected,
            );
        }
        Commands::Orphans {
            untagged,
            absolute_path,
        } => {
            note_search::commands::orphans::handle_orphans(
                &database,
                selected,
                *untagged,
                *absolute_path,
            );
        }
        Commands::Sources => {
            note_search::commands::sources::handle_sources(&database, &pick(&sources, selected));
        }
        Commands::Machine => note_search::commands::machines::handle_machine(),
        Commands::Conflicts => {
            note_search::commands::machines::handle_conflicts(&pick(&sources, selected));
        }
        Commands::Import {
            input,
            output,
            watch,
            interval,
            browser_history,
            browser_history_interval,
            progress,
        } => {
            let import = match input {
                Some(_) if !selected.is_empty() => fail("Use either --input or --source, not both."),
                Some(dir) => vec![sources::for_input(dir, &sources)],
                None => pick(&sources, selected),
            };
            if import.is_empty() {
                fail(
                    "No input directory specified.\n\
                     Use --input <DIR>, set NOTE_SEARCH_DIR or add a [Sources] entry to the config file.",
                );
            }

            if *watch {
                note_search::commands::import::handle_watch_import(
                    &database,
                    &import,
                    output.as_deref(),
                    *interval,
                    *browser_history,
                    *browser_history_interval,

                );
            } else {
                note_search::commands::import::handle_import(
                    &database,
                    &import,
                    output.as_deref(),
                    *browser_history,
                    *progress,

                );
            }
        }
        Commands::Clear { yes } => {
            note_search::commands::clear::handle_clear(&database, selected, *yes);
        }
        Commands::Values { field } => {
            note_search::commands::metadata::handle_values(&database, field, selected);
        }
        Commands::Attributes => {
            note_search::commands::metadata::handle_attributes(&database, selected);
        }
        Commands::Backlinks {
            filename,
            markdown,
            blocks,
        } => {
            note_search::commands::backlinks::handle_backlinks(
                &database, selected, filename, *markdown, *blocks,
            );
        }
        Commands::ListNames => {
            note_search::commands::list_names::handle_list_names(&database, selected);
        }
        Commands::Info { filename } => {
            note_search::commands::info::handle_info(&database, filename, selected);
        }
        Commands::Export {
            filename,
            output,
            stylesheet,
        } => {
            note_search::commands::export::handle_export(
                &database,
                selected,
                filename,
                output.as_deref(),
                stylesheet.as_deref(),
            );
        }
        Commands::Agenda {
            common,
            priority,
            due_date,
            due_date_eq,
            due_date_gt,
            open,
            closed,
            note,
            projects,
            departments,
            persons,
            companies,
            no_summary,
        } => {
            let type_filter = if *projects {
                "project"
            } else if *departments {
                "department"
            } else if *persons {
                "person"
            } else if *companies {
                "company"
            } else {
                "project"
            };

            let sort = common.sort.as_deref().unwrap_or("due");
            note_search::commands::agenda::handle_agenda(
                &database,
                selected,
                sort,
                common,
                priority.as_ref(),
                due_date.as_ref(),
                due_date_eq.as_ref(),
                due_date_gt.as_ref(),
                *open,
                *closed,
                note.as_ref(),
                type_filter,
                *no_summary,
            );
        }
        Commands::Convert { source, output, vision } => {
            let output_dir = write_dir(output.as_ref(), &sources, selected);

            note_search::commands::convert::handle_convert(source, &output_dir, *vision);
        }
        Commands::Reconvert { input, vision } => {
            let dirs = match input {
                None if !selected.is_empty() => pick(&sources, selected)
                    .into_iter()
                    .map(|s| s.dir.to_string_lossy().to_string())
                    .collect(),
                _ => vec![write_dir(input.as_ref(), &sources, selected)],
            };
            for dir in dirs {
                note_search::commands::reconvert::handle_reconvert(&dir, *vision);
            }
        }
        Commands::Linker { subdir } => {
            let note_dir = if selected.is_empty() {
                env::var("NOTE_SEARCH_DIR").unwrap_or_else(|_| ".".to_string())
            } else {
                write_dir(None, &sources, selected)
            };
            note_search::commands::linker::handle_linker(&database, &note_dir, subdir);
        }
        Commands::Jira { jql, output } => {
            let output_dir = write_dir(output.as_ref(), &sources, selected);

            let jql_query = jql.as_deref().unwrap_or("assignee = currentUser()");
            note_search::commands::jira::handle_jira_import(
                jql_query,
                &output_dir,
                output.is_none() && writes_to_extra_source(selected),
            );
        }
        Commands::JiraIssue {
            issue_key,
            output,
            print,
        } => {
            let output_dir = if !selected.is_empty() {
                Some(write_dir(output.as_ref(), &sources, selected))
            } else if *print {
                env::var("NOTE_SEARCH_DIR").ok()
            } else {
                output.clone().or_else(|| env::var("NOTE_SEARCH_DIR").ok())
            };

            note_search::commands::jira::handle_jira_single_issue(
                issue_key,
                output_dir.as_deref(),
                output.is_none() && writes_to_extra_source(selected),
                *print,
            );
        }
        Commands::BrowserHistory {
            date,
            days,
            note_dir,
            use_timestamp,
        } => {
            let source_dir = (note_dir.is_none() && !selected.is_empty())
                .then(|| write_dir(None, &sources, selected));
            note_search::commands::browser_history::handle_browser_history(
                date.as_ref(),
                *days,
                note_dir.as_ref().or(source_dir.as_ref()),
                *use_timestamp,
            );
        }
        Commands::Web { port, host, watch } => {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let mut import = pick(&sources, selected);
            if import.is_empty() {
                import.push(Source::notes("."));
            }
            rt.block_on(note_search::web::start_server(
                SocketAddr::new(*host, *port),
                database,
                selected.to_vec(),
                *watch,
                import,
            ));
        }
        Commands::CreateNote {
            note_type,
            text,
            timestamp,
            todo,
        } => {
            let note_dir = write_dir(None, &sources, selected);
            let note_path = Path::new(&note_dir);
            match note_search::commands::create_note::create_note(
                note_type, text, note_path, *timestamp, *todo,
            ) {
                Ok(path) => println!("Successfully created note: {}", path.display()),
                Err(e) => {
                    eprintln!("Error: {}", e);
                    process::exit(1);
                }
            }
        }
        Commands::Completions { shell } => {
            let shell = match shell.parse::<Shell>() {
                Ok(s) => s,
                Err(_) => {
                    eprintln!(
                        "Error: unsupported shell '{}'. Supported: bash, zsh, fish, elvish, powershell",
                        shell
                    );
                    process::exit(1);
                }
            };
            let mut cmd = Cli::command();
            let bin_name = cmd.get_name().to_string();
            clap_complete::generate(shell, &mut cmd, bin_name, &mut std::io::stdout());
        }
    }
}
