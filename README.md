# Note Search

All about notes. This packages is split into three pieces

1. A markdown parser called note_search which is written in Rust
2. Some LUA code to create and search for notes within NeoVim.
3. An Emacs package with the same features (`emacs/note-search.el`, see `EMACS.md`).

## note_search Parser

### Features

- **Import**: Parse markdown files and store todos, tags, links, and frontmatter in a SQLite database
- **Search**: Query the database using various filters (tags, links, text, priority, due date, date ranges, etc.)

### Usage

```
note_search [OPTIONS] [COMMAND]
```

#### Commands

- `todos`: Search for todo entries in the database
  - See [Todo Search Options](#todo-search-options) below
- `notes`: Search for notes (documents) in the database
  - See [Note Search Options](#note-search-options) below
- `segments`: Search for segments (header-anchored sections) in the database
  - See [Segment Search](#segment-search) below
- `similar`: Search segments by meaning - embeds a phrase and ranks segments by cosine similarity against their stored embeddings (requires `EMBEDDING_MODEL`, and segments embedded at import time). Long segments are embedded in ~2000-character chunks and score by their best-matching chunk. Headings with no text below them are left out.
  - `<PHRASE>`: Phrase to search for
  - `--tags <tag1,tag2,...>`: Restrict to segments with specified tags (all must match)
  - `--links <link1,link2,...>`: Restrict to segments with specified links (all must match)
  - `--limit <N>`: Maximum number of results (default: 10)
  - `--format <FORMAT>`: Configure output format using placeholders
  - `--absolute-path`: Output absolute paths instead of relative paths
- `search`: One search for when you don't know the exact words - up to three words find the segments that contain them; longer phrases rank segments by keyword relevance (any word) and, if `EMBEDDING_MODEL` is set, by meaning, merged into one list (see [Full-Text Search and Ranking](#full-text-search-and-ranking))
  - `<PHRASE>`: Words or phrase to search for
  - `--tags`, `--links`, `--limit`, `--format`, `--absolute-path`: same as `similar`
- `orphans`: List notes that no other note links to (by filename or alias) - they can only be found by searching for words they contain
  - `--untagged`: Only notes that also have no tags
  - `--absolute-path`: Output absolute paths instead of relative paths
- `sources`: List the data sources: name, directory and number of indexed notes (see [Data Sources](#data-sources))
- `import`: Import the markdown files, documents and images of all data sources into the database (see [Documents and Images](#documents-and-images))
  - `-i, --input <PATH>`: Import only this directory instead of the configured data sources
  - `-o, --output <PATH>`: Output database path (optional, defaults to -d value)
  - `--watch`: Watch mode for continuous monitoring
  - `--interval <SECONDS>`: Watch interval in seconds (default: 60)
  - `--progress`: Show a progress bar with percentage of documents imported
  - `--browser-history`: Also create a browser history note after import
  - `--browser-history-interval <SECONDS>`: Browser history refresh interval in watch mode (default: 28800 / 8h)
- `clear`: Clear all data from the database
  - `--yes`: Confirm clearing without interactive prompt
- `values`: List unique values for a specific field from the database
  - `<FIELD>`: Field to list values for (priority, due_date, link, tag, attr:ATTRIBUTE)
- `attributes`: List all known attribute names from the database
  - See [Listing Attribute Names](#listing-attribute-names) below
- `backlinks`: List documents that link to a given markdown file
  - `<FILENAME>`: Filename to find backlinks for (e.g., `note_search backlinks myfile.md`)
  - `--markdown`: Output backlinks as markdown links instead of plain filenames
  - `--blocks`: Output, as JSON, the heading sections whose own text links to the file (`filename`, `start_line`, `end_line`, `breadcrumb`, `text`); a note that links only from its frontmatter gives one entry with empty text at line 1. Works for a file that doesn't exist yet
- `list-names`: List all note names (filenames without path and extension)
  - See [Listing Note Names](#listing-note-names) below
- `info`: Display all information for a given document
  - `<FILENAME>`: Filename (or filename suffix) of the document to show
  - See [Document Info](#document-info) below
- `export`: Export a note to a standalone HTML file
  - `<FILENAME>`: Filename (or filename suffix) of the note to export
  - `-o, --output <PATH>`: Output HTML file path (defaults to `<note-stem>.html` in the current directory)
  - `--stylesheet <PATH>`: Custom CSS file to use instead of the built-in stylesheet
  - See [Export Note to HTML](#export-note-to-html) below
- `agenda`: Generate an agenda view of projects and their open todos
  - See [Agenda View](#agenda-view) below
- `convert`: Convert a web page or document to a markdown note
  - `<SOURCE>`: URL or file path to convert
  - `-o, --output <PATH>`: Output directory (optional if `NOTE_SEARCH_DIR` is set)
  - `--vision`: For PDFs, transcribe pages with a local Ollama vision-language model (see `OLLAMA_VISION_MODEL`) instead of plain text extraction; requires poppler's `pdftoppm` on `PATH`
  - See [Converting Documents to Notes](#converting-documents-to-notes) below
- `reconvert`: Re-run conversion for every already-converted `type: document` note, overwriting its body in place (frontmatter is kept unchanged)
  - `-i, --input <PATH>`: Directory to scan for converted notes (optional if `NOTE_SEARCH_DIR` is set)
  - `--vision`: For PDF sources, transcribe pages with a local vision-language model instead of plain text extraction
- `linker`: Link project and person names in notes to their wiki links
  - `<SUBDIR>`: Subdirectory within the note root directory to process
  - See [Linking Entity Names](#linking-entity-names) below
- `jira`: Import JIRA issues as markdown notes
  - `[JQL]`: JQL query to filter issues (defaults to issues assigned to current user)
  - `-o, --output <PATH>`: Output directory (optional if `NOTE_SEARCH_DIR` is set)
- `jira-issue`: Fetch a single JIRA issue as markdown
  - `<ISSUE_KEY>`: Issue key to fetch (e.g., `PROJ-123`)
  - `-o, --output <PATH>`: Output directory for saving the issue
  - `-p, --print`: Print to stdout instead of saving to file
  - See [Fetching a Single JIRA Issue](#fetching-a-single-jira-issue) below
- `browser-history`: Import browser history from Safari, Vivaldi, and Firefox
  - `[DATE]`: Date to fetch history for (YYYY-MM-DD, defaults to today)
  - `-n, --days <N>`: Number of days to include (default: 1)
  - `-o, --note-dir <PATH>`: Output directory for the note (defaults to `NOTE_SEARCH_DIR/web/`)
  - `-t, --use-timestamp`: Use last timestamp from previous run (overrides `--days`)
  - See [Browser History Import](#browser-history-import) below
- `web`: Start the JSON API + dashboard web server
  - `-p, --port <PORT>`: Port to serve on (default: 3000)
  - `--watch`: Watch mode, continuously re-import the note directory while serving
  - See [Web Server](#web-server) below
- `create-note`: Dynamically create or append to a note (see [Create Note](#create-note) below)
- `completions`: Generate a shell completion script and print it to stdout
  - `<SHELL>`: One of `bash`, `zsh`, `fish`, `elvish`, `powershell`
  - Use with: `eval "$(note_search completions zsh)"`
- `help`: Show help for a subcommand

All commands accept `-d, --database <PATH>` and `--source <NAME,...>` (see [Data Sources](#data-sources)).

#### Todo Search Options

- `-d, --database <PATH>`: Specify the database file to use (default: ./note.sqlite)
- `--tags <tag1,tag2,...>`: Search for todos with specified tags (all must match)
- `--links <link1,link2,...>`: Search for todos with specified links (all must match)
- `--attributes <key1=value1,key2=value2,...>`: Search for todos with specific attribute values in the header fields
- `--text <search_text>`: Search for todos whose text or note frontmatter contains the specified text (case-insensitive substring)
- `--search-body <search_text>`: Search for text in the note body (case-insensitive)
- `--priority <priority>`: Search for todos with the specified priority
- `--due-date <YYYYMMDD>`: Search for todos due on or before the specified date
- `--due-date-eq <YYYYMMDD>`: Search for todos due exactly on the specified date
- `--due-date-gt <YYYYMMDD>`: Search for todos due on or after the specified date
- `--open`: Search for open todos only
- `--closed`: Search for closed todos only
- `--date-range <RANGE>`: Search for todos created in a date range (today, yesterday, this_week, last_week, this_month, last_month, this_year, last_year)
- `--start-date <YYYYMMDD>`: Search for todos created on or after this date
- `--end-date <YYYYMMDD>`: Search for todos created on or before this date
- `--format <FORMAT>`: Configure output format using placeholders
- `--sort <FIELD>`: Sort results by field (due_date, priority, filename, modified, attr:ATTRIBUTE, text)
- `--list`: List only file locations without todo text
- `--absolute-path`: Output absolute paths instead of relative paths

#### Note Search Options

- `-d, --database <PATH>`: Specify the database file to use (default: ./note.sqlite)
- `--tags <tag1,tag2,...>`: Search for notes with specified tags in frontmatter (all must match)
- `--links <link1,link2,...>`: Search for notes with specified links (all must match)
- `--attributes <key1=value1,key2=value2,...>`: Search for notes with specific attribute values in the header fields. Values match ignoring case, `_` vs space and a trailing `.md` (`Bernd Matthiesen` finds `bernd_matthiesen.md`); `values attr:NAME` lists such spellings once.
- `--text <search_text>`: Full-text search over title, body, and frontmatter; every word must match (see [Full-Text Search and Ranking](#full-text-search-and-ranking))
- `--search-body <search_text>`: Search for text in the note body (case-insensitive)
- `--date-range <RANGE>`: Search for notes created in a date range (today, yesterday, this_week, last_week, this_month, last_month, this_year, last_year)
- `--start-date <YYYYMMDD>`: Search for notes created on or after this date
- `--end-date <YYYYMMDD>`: Search for notes created on or before this date
- `--format <FORMAT>`: Configure output format using placeholders (supports: filename, title, todo_count, link_count, links, tags, created, updated, attr:NAME; `fields` prints all frontmatter as JSON)
- `--sort <FIELD>`: Sort results by field (filename, modified, attr:ATTRIBUTE, text)
- `--list`: List only file locations without note details
- `--absolute-path`: Output absolute paths instead of relative paths

#### Segment Search Options

- `-d, --database <PATH>`: Specify the database file to use (default: ./note.sqlite)
- `--tags <tag1,tag2,...>`: Search for segments with specified tags (all must match)
- `--links <link1,link2,...>`: Search for segments with specified links (all must match)
- `--text <search_text>`: Full-text search over the segment's text and breadcrumb; every word must match
- `--query <QUERY>`: Obsidian-like query syntax (see [Obsidian-like Query Syntax](#obsidian-like-query-syntax) below); overrides `--tags`/`--links`/`--text`
- `--format <FORMAT>`: Configure output format using placeholders
- `--sort <FIELD>`: Sort results by field (filename, modified, text)
- `--list`: List only file locations without segment text
- `--absolute-path`: Output absolute paths instead of relative paths

`notes`, `todos`, `segments`, `search` and `similar` also take `--type <TYPE,...>`: only results whose frontmatter `type` is one of these, e.g. `--type document,image`. Unlike `--attributes`, it also applies together with `--query`.

**Note:** `segments` does not support `--attributes`, `--search-body`, `--date-range`, `--priority`, or `--due-date*` - those are todo/note-specific and not (yet) available for segment search. Within `--query`, `[attr]`/`[attr:value]` still work (they check the containing note's attributes), but plain-word text search only matches the segment's own text and breadcrumb, not the note's frontmatter.

### Segment Search

`todos` and `notes` search whole files. `segments` searches at header granularity: each markdown header (up to level 4), together with everything below it up to the next header of level <=4, is one segment. A tag or link search returns the specific section that references it, not just "this file mentions it somewhere."

#### What Counts as a Segment

- A **header** of level 1-4, plus all text below it (including further sub-headers) up to the next header of level <=4, is one segment. The header line itself is part of the segment's text.
- Headers of level **5 or 6** don't start a new segment - they and everything below them just become part of the enclosing level-<=4 segment's text.
- Content **before the first level-<=4 header** (or a file with no headers at all) forms an implicit root segment with no heading. A file that is entirely blank produces no segments at all.

Fenced code blocks (` ``` `) are kept as part of the enclosing segment's text (a `#` inside one is never mistaken for a heading), but are otherwise scanned like any other text.

#### Cascading Tags, Links, and Attributes, Plus a Breadcrumb

A segment's tags and links are the union of: its own text (header line plus body), every ancestor header's own text, and the whole document's aggregate tags/links (the same set that feeds `note_tags`/`note_links`) - so every segment always carries the full document's tags/links, on top of whatever its own text and ancestor headers add. Frontmatter attributes work the same way but only ever come from the document, since there's no per-heading attribute concept - a note's `[status:active]` matches every one of its segments.

Every segment also carries a `breadcrumb`: the note's filename followed by its ancestor headers' text (not including its own header). Since tags/links/attributes always cascade the same way, breadcrumb is what actually tells two matching segments apart - which section a search hit is *in*, not just that it matched.

Given:

```markdown
---
status: active
---
# Project X #urgent

Kickoff notes with [[SomeLink]].

## Timeline

Milestones for the project.
```

`note_search segments --tags urgent` matches **both** `# Project X` and `## Timeline` - the subsection inherits its parent header's tag. `note_search segments --query "[status:active]"` matches both too, since attributes cascade from the document regardless of heading. The breadcrumb is what distinguishes the two results:

```
"project.md":4 [project.md] # Project X #urgent / ...
"project.md":8 [project.md > Project X #urgent] ## Timeline / ...
```

The default output shows `[breadcrumb]` before the text, and joins a segment's internal newlines with `" / "` for a scannable single line; `{text}` in `--format` does the same.

`segments` also supports the [Obsidian-like `--query` syntax](#obsidian-like-query-syntax) covered below, e.g. `note_search segments --query "(#urgent OR [[ProjectX]])"` to combine tags/links with `OR`/nesting.

#### Segment Output Format

- `{filename}` - The filename containing the segment
- `{line}` / `{start_line}` - The line the segment starts on
- `{end_line}` - The line the segment ends on
- `{text}` - The segment's text, header included (internal newlines joined with `" / "`)
- `{heading_level}` - The heading level (1-4), empty for the implicit root segment
- `{breadcrumb}` - The note's filename followed by its ancestor headers' text (own header not included)
- `{similarity}` - With `search` and `similar`: how close the segment is in meaning to the phrase (at most `1.00`), empty if it wasn't compared (no embedding, or only a heading)

### Full-Text Search and Ranking

Word search in `notes` and `segments` (`--text`, and plain words in `--query`) uses a SQLite full-text index:

- **Word forms**: English stemming plus prefix matching. `meetings` finds "meeting", and `budg` finds "budget" (handy in live pickers).
- **Case and accents**: `über` finds "Über", and a word with umlauts also matches its transliterated spelling (`Müller` finds "Mueller").
- **Whole words**: matching is per word, not per substring. `book` finds "books" but not "notebook". Use `--search-body` for a literal substring match in the body.
- **Ranking**: with no `--sort`, results come back best match first. Notes are scored by how often and where the words appear, with title hits counting most, then frontmatter, then body. An explicit `--sort` still wins.
- **Fallback**: if nothing contains all the words, the search is retried matching any of them. A note on stderr says so, and every other filter still applies.

`todos --text` and the todo side of `--query` words stay a case-insensitive substring match on the todo text and frontmatter.

`note_search search "<phrase>"` goes one step further for segments. It combines the keyword ranking with meaning-based ranking (when `EMBEDDING_MODEL` is set) using reciprocal rank fusion, so a section ranks high if it's near the top of either list. Phrases of up to three words are searched by keyword only: sections with all the words or, if there are none, with any of them. Use `similar` to search by meaning with fewer words. `--filter "status:done modified:<7d"` limits it to notes that match this [query](#syntax-elements).

### Obsidian-like Query Syntax

`todos`, `notes`, and `segments` all support a `--query` flag that accepts an Obsidian-inspired search syntax. When `--query` is provided, it overrides the individual `--tags`, `--links`, `--text`, and (for `todos`/`notes`) `--search-body` flags.

#### Syntax Elements

| Syntax | Meaning | Example |
| -------- | --------- | -------- |
| `word` | Full-text search: note title, body, and frontmatter (segments: text and breadcrumb; todos: substring of todo text and frontmatter) | `meeting` |
| `"quoted words"` | Search for an exact phrase | `"project alpha"` |
| `#tag` | Search for a tag | `#urgent` |
| `[[link]]` | Search for a wiki link reference | `[[ProjectX]]` |
| `@name` | Synonym for `[[name]]` (link search) | `@ProjectX` |
| `[attribute]` | Search for notes where an attribute is defined | `[status]` |
| `[attribute:value]` | Search for notes with a specific attribute value | `[type:meeting]` |
| `attribute:value` | Same as `[attribute:value]`, for any attribute that a note has; `a,b` for one of several values, `_` for a space. Names that aren't attributes, and words in quotes (`"status:done"`), are text | `status:open,done` |
| `modified:time`, `created:time` | Changed or created in this time: an age (`<7d` not older than 7 days, `>1y` older; units `h`, `d`, `w`, `m` months, `y`), a day, month or year (`2026-12-24`, `2026-12`, `2026`, also after `<`, `<=`, `>`, `>=`), or `today`, `yesterday`, `this_week`, `last_month`, ... For JIRA issues the time in JIRA, for todos that of their note. Other attributes with a date accept the same, like `due:<2027` | `modified:<7d` |
| `(expr OR expr)` | Logical OR between expressions | `(bug OR feature)` |
| `-term` / `NOT term` | Exclude matches of any term or group (`NOT` must be uppercase) | `-#archived`, `NOT [[Old]]`, `-(draft OR wip)` |

#### How It Works

- **Implicit AND**: All terms at the same level are combined with AND. A note must match all of them.
- **OR groups**: Use parentheses with `OR` to match any of the alternatives.
- **Nesting**: Parentheses can be nested for complex queries.
- **Exclusion**: `-` directly before a term (no space) or `NOT term` drops matches of that term. A `-` inside a word (`e-mail`) is literal.
- **Fallback**: if no result contains all the top-level words, the words are retried as "any of them". Tags, links, attributes and exclusions still apply.

#### Examples

```bash
# Simple text search
note_search notes --query "meeting"

# Multiple words (AND) — note must contain all words
note_search notes --query "project alpha review"

# Tags and links
note_search notes --query "#urgent [[ProjectX]]"

# @name as link synonym
note_search notes --query "@ProjectX #active"

# Attribute exists
note_search notes --query "[status]"

# Attribute with specific value
note_search notes --query "[type:meeting]"

# OR grouping
note_search notes --query "(bug OR feature)"

# Mixed AND with OR
note_search notes --query "#urgent (bug OR feature)"

# Complex query with all syntax elements
note_search notes --query "word1 [[note1]] #tag1 [status:draft] (word2 OR word3)"

# Works for todos too
note_search todos --query "[author:John] #action follow"

# Works for segments too - find the specific header-anchored section
note_search segments --query "(#urgent OR [[ProjectX]])"

# Exclude archived notes
note_search notes --query "migration -#archived"
```

#### Due Date Search Examples

Search for todos due exactly on a specific date:

``` bash
note_search todos --due-date-eq 20260315
```

Search for todos due before or on a date (overdue and due today):

``` bash
note_search todos --due-date 20260315
```

Search for todos due on or after a date (future tasks):

``` bash
note_search todos --due-date-gt 20260315
```

Combine with other filters:

``` bash
# Overdue high priority tasks
note_search todos --due-date 20260314 --priority A --open

# Tasks due tomorrow exactly
note_search todos --due-date-eq 20260316
```

#### Date Range Search

Search for todos based on the note's creation date (from the `created` field in YAML frontmatter):

**Note:** The `created` field should be in `YYYY-MM-DD` format in your markdown frontmatter:

``` markdown
---
title: My Note
created: 2026-03-27
---
```

**Relative Date Ranges (for todos):**

``` bash
# Todos from notes created today
note_search todos --date-range today

# Todos from notes created yesterday
note_search todos --date-range yesterday

# Todos from notes created this week (Monday-Sunday, ISO 8601)
note_search todos --date-range this_week

# Todos from notes created last week
note_search todos --date-range last_week

# Todos from notes created this month
note_search todos --date-range this_month

# Todos from notes created last month
note_search todos --date-range last_month

# Todos from notes created this year
note_search todos --date-range this_year

# Todos from notes created last year
note_search todos --date-range last_year
```

**Relative Date Ranges (for notes):**

``` bash
# Notes created today
note_search notes --date-range today

# Notes created this week
note_search notes --date-range this_week

# Notes created this month
note_search notes --date-range this_month
```

**Custom Date Ranges:**

``` bash
# Todos from notes created on or after a specific date
note_search todos --start-date 20260101

# Todos from notes created on or before a specific date
note_search todos --end-date 20260331

# Todos from notes created within a date range
note_search todos --start-date 20260101 --end-date 20260331

# Notes created within a date range
note_search notes --start-date 20260101 --end-date 20260331
```

**Combine with other filters:**

``` bash
# Recent urgent tasks from notes created this week
note_search todos --date-range this_week --tags urgent --open

# High priority tasks from notes created in January
note_search todos --start-date 20260101 --end-date 20260131 --priority A

# Completed tasks from notes created yesterday
note_search todos --date-range yesterday --closed

# Notes created this week with specific tags
note_search notes --date-range this_week --tags project
```

#### Sorting Results

Sort todo results by various fields:

``` bash
# Sort by due date (earliest first, NULLs last)
note_search todos --open --sort due_date

# Sort by priority (A-Z, NULLs last)
note_search todos --open --sort priority

# Sort by filename
note_search todos --open --sort filename

# Sort by file modification time (most recent first)
note_search todos --open --sort modified

# Sort by todo text alphabetically
note_search todos --open --sort text

# Sort by a document attribute (e.g., author from YAML frontmatter)
note_search todos --open --sort attr:author

# Combine with other filters
note_search todos --tags urgent --sort due_date --open
```

Sort note results by various fields:

``` bash
# Sort by filename
note_search notes --sort filename

# Sort by file modification time (most recent first)
note_search notes --sort modified

# Sort by title alphabetically
note_search notes --sort text

# Sort by a document attribute
note_search notes --sort attr:author
```

#### Clearing the Database

Clear all data from the database (with confirmation prompt):

``` bash
# Clear default database (asks for confirmation)
note_search clear

# Clear specific database (asks for confirmation)
note_search -d /path/to/database.sqlite clear

# Clear without confirmation (--yes flag)
note_search clear --yes

# Combined with database flag
note_search -d my_notes.db clear --yes
```

**Warning**: The `clear` command permanently deletes all markdown data and todo entries from the database. This operation cannot be undone.

#### Listing Unique Values

List all unique values for specific fields in the database:

``` bash
# List all unique priorities
note_search values priority

# List all unique due dates
note_search values due_date

# List all unique tags
note_search values tag

# List all unique links
note_search values link

# List all unique values for a specific attribute (from YAML frontmatter)
note_search values attr:author
note_search values attr:type

# With specific database
note_search -d my_notes.db values priority
```

**Supported fields:**

- `priority` - Unique priority values (A, B, C, etc.)
- `due_date` - Unique due dates (YYYYMMDD format)
- `tag` - Unique tags found in todos
- `link` - Unique links found in todos
- `attr:ATTRIBUTE` - Unique values for a specific document attribute (e.g., `attr:author`, `attr:title`)

#### Listing Attribute Names

List all known YAML frontmatter attribute names found across the database (useful for discovering what you can pass to `values attr:NAME` or `--attributes`):

``` bash
note_search attributes

# With specific database
note_search -d my_notes.db attributes
```

#### Listing Note Names

List all note names (filenames without their directory path or `.md` extension) — handy for autocompletion or piping into other tools:

``` bash
note_search list-names
```

#### Document Info

Show all stored information for a single document (title, frontmatter attributes, todos, links, and backlinks):

``` bash
# Exact filename
note_search info myfile.md

# Matches by suffix if not found exactly (e.g. projects/myfile.md)
note_search info myfile.md
```

If multiple documents match by suffix, the command lists the candidates and asks you to specify the full path.

#### Finding Backlinks

List all documents that link to a specific markdown file:

``` bash
# Find all documents that link to myfile.md
note_search backlinks myfile.md

# With specific database
note_search -d my_notes.db backlinks important_doc.md

# Output as markdown links instead of plain filenames
note_search backlinks myfile.md --markdown
```

This searches for both wiki-style links (`[[filename]]`) and markdown links (`[text](filename.md)`). The command looks for links in:

- Document-level links stored in the markdown_data table
- Todo-level links stored in the todo_entries table

#### Importing JIRA Issues

Import JIRA issues as markdown notes with frontmatter and comments:

``` bash
# Import issues assigned to current user
note_search jira

# Import with custom JQL query
note_search jira "project = PROJ AND status = Open"

# Import to specific output directory
note_search jira "assignee = currentUser()" -o ./my_notes
```

**Prerequisites:**

- Set `JIRA_SERVER` environment variable to your JIRA instance URL
- Set `JIRA_API_TOKEN` environment variable to your JIRA API token (or the legacy `JIRA_KEY`)

**Example setup:**

``` bash
export JIRA_SERVER="https://company.atlassian.net"
export JIRA_API_TOKEN="your-api-token-here"
```

The command creates markdown files in `<output_dir>/jira/` with:

- YAML frontmatter containing issue metadata (key, status, priority, assignee, reporter, labels, dates)
- Issue description
- All comments with author and timestamp

#### Fetching a Single JIRA Issue

Fetch one JIRA issue as markdown without importing a whole directory:

``` bash
# Print to stdout
note_search jira-issue PROJ-123 --print

# Save to a directory
note_search jira-issue PROJ-123 -o ./my_notes

# No output directory and no --print defaults to printing to stdout
note_search jira-issue PROJ-123
```

Uses the same `JIRA_SERVER` / `JIRA_API_TOKEN` (or `JIRA_KEY`) prerequisites as `jira`.

#### Agenda View

Generate a project/department/person/company-centric view of open todos, grouped by note:

``` bash
# Agenda across all project notes (type: project), sorted by due date
note_search agenda

# Agenda for a specific note
note_search agenda myproject.md

# Agenda scoped to persons or companies instead of projects
note_search agenda --persons
note_search agenda --companies
note_search agenda --departments

# Filter like todos: priority, due date, open/closed, tags, text, etc.
note_search agenda --priority A --open

# Hide the summary section
note_search agenda --no-summary
```

The agenda groups open (by default) todos under the project/person/company note that owns them (matched by `type` in YAML frontmatter), and accepts the same filtering flags as [Todo Search Options](#todo-search-options) via `CommonSearchArgs`, plus `--priority`, `--due-date`, `--due-date-eq`, `--due-date-gt`, `--open`, `--closed`.

#### Converting Documents to Notes

Convert a web page, GitHub page, Reddit thread, email, Outlook message, or office document into a markdown note with frontmatter:

``` bash
# Web page
note_search convert https://example.com/article -o ./my_notes

# Reddit discussion (thread + top comments)
note_search convert https://reddit.com/r/rust/comments/xyz -o ./my_notes

# GitHub page
note_search convert https://github.com/owner/repo/issues/1 -o ./my_notes

# Email (.eml) or Outlook message (.msg)
note_search convert ./message.eml -o ./my_notes
note_search convert ./message.msg -o ./my_notes

# Office documents (.docx, .pdf)
note_search convert ./report.docx -o ./my_notes
note_search convert ./report.pdf -o ./my_notes
```

The source type is auto-detected from the URL/extension. If `-o` is omitted, `NOTE_SEARCH_DIR` is used.

#### Linking Entity Names

Scan markdown files under a subdirectory of `NOTE_SEARCH_DIR` and rewrite plain-text mentions of known project/person names (pulled from the database) into `[[wiki links]]`:

``` bash
# Link entity names found in files under NOTE_SEARCH_DIR/projects
note_search linker projects
```

Requires the database to already be populated (`note_search import` first). Names are matched longest-first to avoid partial-match collisions.

#### Browser History Import

Import browser history from Safari, Vivaldi, and Firefox into a markdown note:

``` bash
# Today's history from all supported browsers
note_search browser-history

# Specific date
note_search browser-history 2026-07-15

# Last 7 days
note_search browser-history --days 7

# Continue from the last recorded timestamp instead of a fixed day range
note_search browser-history --use-timestamp

# Custom output directory (defaults to NOTE_SEARCH_DIR/web/)
note_search browser-history --note-dir ./my_notes/web
```

Also runs automatically during `import --watch` when `--browser-history` is passed; see the `import` section above.

#### Web Server

Serve a search page and JSON API over the same database used by the CLI:

``` bash
# Start on the default port (3000)
note_search web

# Custom port
note_search web --port 8080

# Only reachable from this computer (default: from the whole network, without a password)
note_search web --host 127.0.0.1

# Watch mode: keep re-importing NOTE_SEARCH_DIR while serving
note_search web --watch
```

The page is laid out like a desktop search: search box on top, the *Refine* panel on the left, categories (notes, documents, images, ...) above the result list, and a preview of the selected file below it, or next to it in windows from 1300 pixels wide (`◨` and `⬓` above the results move or hide it). *Search in* offers:

- **Content** — sections that contain the words; from four words on, those that best match the words and, with `EMBEDDING_MODEL`, the meaning, like `note_search search` and `SPC n /` in Emacs. Limit it with `#tag`, `@note` or `[[note]]`, `in:source`, `type:document`, `modified:<7d` and any other `attribute:value`.
- **File names** — files where every word is part of the path, title, `#tag`, `@link` or an attribute (`people:alex`), newest first, like `note-search-open-note` in Emacs. `!word` leaves files out. The filters of *Content* work here too, but a part of an attribute's value is enough.
- **Notes and todos** — the `--query` syntax.

While typing `#`, `@`, `[[`, `in:` or an attribute like `status:` or `modified:` (see [above](#syntax-elements)), a list completes the tag, note, source or value; `:` lists the attributes. `?` next to the search box explains the syntax; its examples can be clicked.

The categories show how many files match. *All* lists the best three of each, code last, and *Show all* the rest. Searches from four words on have no such numbers, as they only rank the best matches. The address of a search or an open file can be bookmarked; it doesn't include the ticked data sources.

The panel on the left also limits a search to files *changed* in the last days (for JIRA issues, when the issue was changed) and to those with a type, person or tag; all ticked ones must apply. The numbers are missing for searches from four words on. Results can be sorted newest first. Before a search, the page shows open todos and the latest notes and documents.

`▦` above the results (or `Alt+P`) shows pictures in several columns instead of the list: images and the first page of documents without a name (the tooltip has it), for other files a page with the start of the text and the title. `↑` `↓` go to the row above or below, and `←` `→` to the next picture once the results have the focus (click one). The slider next to `▦` changes the size of the pictures. The browser remembers both.

Each result shows the file name, the matching text (for code, the matching lines with their numbers) and a picture: the image itself, or the first page of a PDF, Word or Excel file (also for a note converted from a file next to it). For notes and code it is a small page with the start of the text, for mails one with the subject, sender, recipients, date, attachments and the start of the message (as plain text, without the pictures and layout of the mail). Source code is colored by its language, as are code blocks with a language in notes (not Zig and Terraform). `◀` `▶` in the preview go through the marked words, `↑` `↓` select another result, and a double click or *Open* shows the whole file. *Show in folder* selects the file in Finder (elsewhere it opens the folder), for a converted note the document it came from. *Edit in Emacs* opens a note or code file at the match in the running Emacs (needs `emacsclient` and `M-x server-start` or a daemon). Both are only offered on the computer the server runs on.

Shortcuts, also while typing in the search box (elsewhere the letter alone is enough):

| Keys | Action |
|---|---|
| `Alt+S` (`⌥S`) | Show or hide the panel on the left (also `◧` at the top) |
| `Alt+R` (`⌥R`) | Show or hide the preview on the right |
| `Alt+B` (`⌥B`) | Show or hide the preview at the bottom |
| `Alt+P` (`⌥P`) | Show the results as pictures or as a list |
| `Alt+D` (`⌥D`) | Show the selected file in its directory |
| `Alt+O` (`⌥O`) | Open the selected file |

The page needs no internet connection: its libraries and fonts are part of the program (licenses at `/static/LICENSES.txt`). Only pictures that a note links to on other sites are loaded from there.

Pages are rendered with `pdftoppm` (poppler) for PDFs and, for the other formats, Quick Look on macOS or LibreOffice (`soffice`) elsewhere, and kept in the user's cache directory (`note_search/previews`). Without these programs, results have an icon instead; HEIC and TIFF images need macOS.

##### Preferences

*Edit data sources…* (or ⚙) lists the [data sources](#data-sources). Ticked ones are searched; the browser remembers that. [Mail](#mail) is not ticked at first. Sources can also be added and removed there, which changes the `[Sources]`, `[Code]` and `[Mail]` sections of the config file; new ones are imported right away. This is only possible at `http://localhost:<port>` on the computer the server runs on, because the server listens on all network interfaces by default and a source makes a directory readable. A removed source's files stay in the database until `clear --source <name>`.

##### Endpoints

- `GET /` — the page
- `GET /api/find` — the content and file name search (`q`, `mode=content|files`, `category`, `sources`)
- `GET /api/preview` — image or first page of a file in the database (`filename`)
- `GET /api/sources`, `PUT /api/sources` — list and replace the data sources
- `GET /api/search` — JSON search endpoint (`text`, `q` for the Obsidian-like query syntax, `attributes`, `kind`, `sources`)
- `GET /api/note` — a single note's title, content, backlinks, and other daily notes of its day as JSON
- `GET /api/conflicts`, `GET /api/conflict` — the copies Syncthing made after conflicts, and the text of one (`copy`) and its file
- `GET /api/tags`, `GET /api/links` — distinct tag/link values, used for `@`/`#` autocomplete in the search box
- `GET /api/graph` — the full note-link graph (nodes + edges) backing the graph view

##### Graph View

Open it with "🕸 Graph view" in the Refine panel (shows every note and link), or from a
note's "🕸 View in Graph" button (shows just that note plus its direct neighbors — an
"ego network" view with the note's content in a preview pane below the graph).

Node interactions:

- **Click** — global graph: opens the note. Ego-network view: selects the node and loads
  its content into the preview pane below, without redrawing the graph.
- **Alt+Click** — expand. Global graph: switches to the ego-network view centered on that
  node. Ego-network view: reveals that node's own direct neighbors too.
- **Shift+Click** — removes the node from the current view only (visual declutter, not a
  data change — resets the next time the graph view is opened).
- **Drag** — repositions a node; it stays pinned wherever you drop it instead of springing
  back into the force layout.
- Scroll/pinch to zoom, drag empty canvas to pan.

### Quick Search Window (macOS)

`macos/` has a small app that searches from anywhere, like Alfred. It asks `note_search web`, which must be running on the same Mac. Build it with Xcode's command line tools and start it:

```bash
macos/build.sh
cp -R "target/Note Search.app" /Applications/
open -a "Note Search"
```

`⌃⌥Space` shows and hides the window, as does the icon in the menu bar, which also has "Data Sources…" and "Start at Login". The search understands the same filters as the web page and suggests `#tags`, `@notes`, sources, and the names (after `:`) and values of attributes. `↑` `↓` choose a suggestion, `⇥` or `↩` takes it.

| Key | Action |
| --- | --- |
| `↑` `↓` | select a result |
| `↩` | open: notes and source code in Emacs, documents, images and mails in their own program |
| `⌘↩` | show the file, or the document a note was converted from, in Finder |
| `⇥` | complete the filter at the cursor; otherwise switch between content and file names |
| `⌘P` | show the results as pictures in columns or as a list (also the button next to the gear); `←` `→` then select too |
| `⌘+` `⌘−` | larger or smaller pictures, one to five next to each other (also the slider at the bottom) |
| `⌘←` | back, after following a link to another note in the preview |
| `Esc` | close the suggestions, then the window |

"Data Sources…" (also the gear in the window, or `⌘,`) lists the [data sources](#data-sources) and adds new ones: enter a name and choose a directory. It is written to the config file and scanned right away; `web --watch` then keeps it up to date. ⊖ removes a source from the config file; its files stay in the database until `clear --source <name>`. Adding sources with source code or mail is possible in the [web page's preferences](#preferences).

If the server is not at `http://localhost:3000`: `defaults write com.note_search.quick server http://localhost:8080`, then restart the app.

### Quick Search Window (Linux)

`linux/` has the same window for Wayland desktops. It needs GTK 4.12, libadwaita 1.6, WebKitGTK 6.0, gtk4-layer-shell and PyGObject, and `note_search web` running on the same computer:

```bash
sudo pacman -S --needed python-gobject gtk4 libadwaita webkitgtk-6.0 gtk4-layer-shell   # Arch
linux/install.sh        # into ~/.local
note-search-quick
```

`note-search-quick` shows and hides the window. Wayland programs can't choose a global shortcut themselves, so bind a key to it in the desktop's settings, for example in Hyprland:

```ini
bind = CTRL ALT, SPACE, exec, ~/.local/bin/note-search-quick
```

The icon in the bar (if the desktop shows such icons) does the same; its menu has "Data Sources…", "Start at Login" and "Quit". `note-search-quick --background` starts it without showing the window.

The window works like the one for macOS, with these keys: `Ctrl+↩` instead of `⌘↩` opens the folder of the file, `Alt+←` instead of `⌘←` goes back, `Ctrl+P` instead of `⌘P` switches between pictures and list, `Ctrl++` and `Ctrl+−` instead of `⌘+` and `⌘−` change the size of the pictures, `Ctrl+,` instead of `⌘,` opens the data sources. A click next to the window closes it.

If the server is not at `http://localhost:3000`, set `NOTE_SEARCH_SERVER`, for example with `NOTE_SEARCH_SERVER=http://localhost:8080` in `~/.config/environment.d/note_search.conf`, and log in again.

On desktops without the layer-shell protocol (GNOME), it is an ordinary window that the desktop places.

### Environment Variables

You can set default values using environment variables:

- `NOTE_SEARCH_DATABASE`: Default database path (overridden by `-d` flag)
- `NOTE_SEARCH_DIR`: Your notes directory, the data source `notes`; new notes are written here by default
- `NOTE_SEARCH_CONFIG`: Path to the configuration file (data sources, attribute mapping, tag aliases) (overrides the default `~/.config/note_search/config` path)
- `JIRA_SERVER`: URL of the JIRA server (e.g., `https://company.atlassian.net`)
- `JIRA_API_TOKEN`: API token for JIRA authentication (preferred)
- `JIRA_KEY`: Legacy API token for JIRA authentication; used as a fallback when `JIRA_API_TOKEN` is not set
- `JIRA_CA_CERTIFICATE`: Path to a PEM bundle used to verify the JIRA server's host certificate (optional). Added as an additional root certificate.
- `JIRA_HOST_CERTIFICATE`: Path to a PKCS#12 archive (`.p12`/`.pfx`) used as the client identity for mutual TLS (optional). Decrypted with `JIRA_HOST_CERTIFICATE_PASSWORD`.
- `JIRA_HOST_CERTIFICATE_PASSWORD`: Password for the PKCS#12 archive specified by `JIRA_HOST_CERTIFICATE` (required when `JIRA_HOST_CERTIFICATE` is set)
- `EMBEDDING_MODEL`: Name of the Ollama model used to compute segment embeddings on import (e.g. `nomic-embed-text`). If unset, no embeddings are generated. Long segments embedded by an older version (before chunking) are re-embedded on the next full `import`. If Ollama can't be reached during an import, `import --watch` and `web --watch` add the missing embeddings at a later check; otherwise run `import` again.
- `OLLAMA_HOST`: Base URL of the Ollama server used for embeddings and `--vision` PDF conversion (default `http://localhost:11434`).
- `OLLAMA_VISION_MODEL`: Ollama vision-language model used by `convert --vision` / `reconvert --vision` (default `minicpm-v`).

#### Environment Variable Examples

``` bash
# Set defaults in your shell profile
export NOTE_SEARCH_DATABASE="$HOME/.notes/note.sqlite"
export NOTE_SEARCH_DIR="$HOME/notes"

# Set JIRA credentials (required for jira command)
export JIRA_SERVER="https://company.atlassian.net"
export JIRA_API_TOKEN="your-api-token-here"
# (optional) mTLS / custom CA for a JIRA server behind a host certificate
export JIRA_CA_CERTIFICATE="/etc/ssl/jira-ca.pem"
export JIRA_HOST_CERTIFICATE="/etc/ssl/jira-client.p12"
export JIRA_HOST_CERTIFICATE_PASSWORD="your-pkcs12-password"

# (optional) enable segment embeddings on import via Ollama
export EMBEDDING_MODEL="nomic-embed-text"
export OLLAMA_HOST="http://localhost:11434"  # defaults to this if unset

# Now you can search without specifying -d
note_search --open

# And import without specifying --input
note_search import

# Import JIRA issues
note_search jira

# CLI flags still override environment variables
note_search -d /other/db.sqlite --open  # Uses /other/db.sqlite instead of default
```

### Data Sources

A data source is a directory whose markdown files, [documents and images](#documents-and-images) are indexed. `NOTE_SEARCH_DIR` is the built-in source `notes`. Add more in the `[Sources]` section of `~/.config/note_search/config`, one `name=directory` per line:

```ini
[Sources]
jira=~/Documents/jira
```

`import` (also with `--watch`, and `web --watch`) indexes all sources into the one database, and searches cover all of them except [mail](#mail). `--source` limits any command to some of them:

```bash
note_search sources                                  # list name, directory, note count
note_search notes --text alarm                       # all sources but mail
note_search notes --text alarm --source jira         # only jira
note_search todos --open --source notes,jira
note_search import --source jira                     # re-import only jira
note_search web --source notes                       # serve only notes
note_search clear --source jira                      # remove jira from the database
```

- Commands that write notes (`convert`, `jira`, `jira-issue`, `browser-history`, `create-note`, `linker`) use `NOTE_SEARCH_DIR` unless `--source` names one other source; an explicit output directory wins. `jira --source jira` saves issues directly in that directory, not in a `jira/` folder below it.
- `backlinks`, `orphans` and `agenda` limit the notes and todos they list; links and projects are still resolved across all sources.
- Results from `notes` show paths relative to `NOTE_SEARCH_DIR`; results from other sources always show absolute paths, so equal file names don't clash.
- Names may contain letters, digits, `-` and `_`. Directories must be absolute or start with `~/`, and must not lie inside one another.
- In a source named `jira`, very short sections are left out of the segment index, as for a `jira/` folder in your notes.
- For a directory with source code, use the `[Code]` section instead, see [Source Code](#source-code); for your mail program's mailboxes the `[Mail]` section, see [Mail](#mail).
- After removing a source from the config, its notes stay in the database until you run `clear --source <name>`. If a source's directory is missing (e.g. an unmounted disk), import reports an error and keeps its notes.
- `import --watch` reads the config once at start; restart it after changing `[Sources]`, `[Code]` or `[Mail]`. `web --watch` notices changes by itself.
- Sources can also be added and removed in the [web page's preferences](#preferences), and in the quick search window ([macOS](#quick-search-window-macos), [Linux](#quick-search-window-linux); the one for Linux can only add).

### Attribute Mapping Configuration

You can configure `note_search` to automatically map and unify attribute names from your markdown documents. This is useful if you have notes that use different terms (e.g., `participant` vs `participants`) for the same concept and want them stored under a single attribute name.

By default, the configuration is read from `~/.config/note_search/config`. You can override this location using the `NOTE_SEARCH_CONFIG` environment variable.

The file uses the standard INI format:

```ini
[Mapping]
participants=people
participant=people
projects=project
```

With this configuration, whenever `note_search` imports a document containing `participants` or `participant` in its frontmatter or as a markdown heading, those values will be automatically merged into the `people` attribute and the original attribute names will be removed.

For example, if a note has:

```markdown
---
participant: [[Alice]]
participants:
  - [[Bob]]
  - [[Carol]]
---

# People
- [[Dave]]
```

All four names will be combined into a single `people` attribute in the database.

#### Tag Aliases

A `[Tags]` section makes different spellings of a tag search as one. Each line maps a spelling to its canonical tag (`#` is optional), and searching for any of them finds all of them:

```ini
[Tags]
meetings=meeting
mtg=meeting
```

With this, `--tags meeting`, `#meetings` and `#mtg` all match notes tagged with any of the three. Stored tags are unchanged, so edits to this section apply immediately without re-importing.

### Note Aliases

A note's frontmatter `aliases:` (a string or a list) gives it extra names for link matching, as in Obsidian:

```markdown
---
aliases: [Apollo, Project X]
---
```

For a note `projects/ProjectX.md` with these aliases, `--links ProjectX`, `--links Apollo`, `[[Project X]]` and `@Apollo` all find notes linking to it under any of its names. `backlinks projects/ProjectX.md` lists them too, and `orphans` counts them as incoming links. Alias values keep their original spelling (no umlaut transliteration), since they're compared with link text.

### Tags as Frontmatter Values

A frontmatter value written as a tag also tags the note. The attribute keeps only the tag's last part, without `#`:

```markdown
---
type: #meeting
tag: #project/tse/meeting
project: [[tse]]
---
```

This note gets the tags `meeting`, `project`, `project/tse` and `project/tse/meeting` (so `--tags project/tse` and `#meeting` find it), and the attributes `type = meeting`, `tag = meeting` and `project = tse`. Only values starting with `#` count; everything up to the next `#` is one tag, so `#person/guicela vega/meeting` is the tag `person/guicela_vega/meeting` (`_` and space match the same in searches). `[[tse]]` and `tse` are the same value. Existing notes pick this up on the next full import: `note_search import`, or restarting `import --watch`, which re-reads every file on start.

### Attributes From Linked Notes

Linking to a note that has a `type:` counts as having that type as an attribute. If `project/tse.md` has `type: project` and `person/harald stürmer.md` has `type: person`, a meeting note containing `[[tse]]` and `[[harald stürmer]]` matches `--attributes project=tse`, `--attributes "person=harald stürmer"` and `[project:tse]`, without listing them in its own frontmatter. This works for every type, in `notes`, `todos`, `segments` and `--query`. The linked note is found by file name or alias, ignoring case and treating `_` as a space. It's checked at search time, so changing a note's `type` takes effect immediately. These inferred attributes don't appear in the note's stored frontmatter or in `values attr:NAME`.

Umlauts written as a letter plus a combining diaeresis (as macOS file names store them) match the typed `ü` in links, tags and these attributes.

### Umlaut Transliteration

Frontmatter attribute *values* are transliterated at import time: German umlauts and `ß` are converted to their ASCII digraph counterparts (`ä`->`ae`, `ö`->`oe`, `ü`->`ue`, `Ä`->`Ae`, `Ö`->`Oe`, `Ü`->`Ue`, `ß`->`ss`), regardless of case or where in the value they appear. This applies recursively to array-valued attributes too.

```markdown
---
author: Jürgen Müller
city: Köln
---
```

is stored (and searched, via `--attributes`, `[attr:value]`, and `values attr:NAME`) as `author: Juergen Mueller`, `city: Koeln`. Search values are transliterated the same way, so `[author:Jürgen Müller]` and `[author:Juergen Mueller]` both match. Only attribute **values** are affected - attribute keys, `aliases`, tags, links, titles, and body text keep their original spelling.

### Tag Hierarchy

Tags support hierarchies using forward slashes (`/`). When a note contains a tag like `#project/alpha`, `note_search` automatically expands it to include all parent tags.

For example, a note containing:

```markdown
This task is related to #project/alpha/feature.
```

Will be automatically tagged with:

- `project`
- `project/alpha`
- `project/alpha/feature`

This allows you to search for a parent tag (e.g., `project`) to find all notes within that category, while still being able to drill down into specific sub-tags when needed.

### Notes From Several Computers

If you write notes on several computers, let a program like [Syncthing](https://syncthing.net) keep the directories in step, and run `note_search web --watch` on each. Don't share the database: it is made from the files, and has paths that are only right on one computer.

So that two computers don't write to the same daily note, give all but your main one a name in their config file, which must not be shared either:

```ini
[Machine]
name=laptop
```

- `create-note`, Emacs and Neovim then write to `2026-12-29-laptop.md` instead of `2026-12-29.md`. `note_search machine` prints the name.
- `[[2026-12-29]]` opens the note without a machine's name; if there is none, this computer's, then another's.
- The web page and the quick search windows show the day's other notes below a daily note. In Emacs, `M-x note-search-same-day` opens them, in Neovim `:NoteSameDay`.
- `created:2026-12-29` finds all of them, by the `created` attribute in the frontmatter.

If a file was changed on two computers before they were in step, Syncthing keeps the other version as `name.sync-conflict-….md`. Such copies are not imported. They are listed

- on the web page's start page, under "Conflicts to resolve", with both versions side by side,
- by `note_search conflicts`, as `copy<TAB>file`,
- by `M-x note-search-conflicts` in Emacs (with Ediff) and `:NoteConflicts` in Neovim (as a diff).

Take over into the file what is missing there, then delete the copy.

Files in hidden directories, such as Syncthing's `.stversions`, are not imported.

### Create Note

You can dynamically create or append to notes using the `create-note` command. Currently, the `daily` type is supported, which creates a daily note for the current day (if it doesn't exist) and appends text under the `## Yournal` heading.

```bash
# Append text to today's daily note
note_search create-note -t daily "This is a new entry inside the daily note"
```

The note path defaults to `$NOTE_SEARCH_DIR`. If the daily note does not exist, it will be created using the `daily.md` template. The system searches for templates in the following locations (in order):

1. `~/.local/share/note_search/templates/daily.md`
2. `$NOTE_SEARCH_DIR/templates/daily.md`

The following placeholders are supported in the template:

- `{{date}}` / `{{today}}` — The current date in `YYYY-MM-DD` format
- `{{time}}` — The current time in `HH:MM` format
- `{{date_human}}` — A human-readable date format (e.g., `Tuesday, May 19, 2026`)

If the `## Yournal` heading is missing, it will be appended to the end of the file along with the new entry.

### Export Note to HTML

Convert a single note to a standalone HTML file, styled with a built-in stylesheet:

```bash
# Writes ./daily-2026-08-26.html
note_search export daily/2026-08-26.md

# Custom output path
note_search export projects/foo.md --output /tmp/foo.html

# Use your own CSS instead of the built-in stylesheet
note_search export projects/foo.md --stylesheet ./my-notes.css
```

`FILENAME` is matched the same way as `note_search info`: an exact `filename` match first, then a
suffix match (e.g. `foo.md` matches `projects/foo.md`) if unambiguous. The note's Markdown body
is rendered to HTML (tables, strikethrough, task lists, and footnotes are supported) and wrapped
in a page with an embedded `<style>` block. Without `--output`, the file is written as
`<note-stem>.html` in the current directory.

PDF export is not currently supported — there's no solid pure-Rust HTML-to-PDF renderer, so it
would require shelling out to an external tool (e.g. headless Chrome). Pipe the HTML output
through a tool like `wkhtmltopdf` or Chrome's `--headless --print-to-pdf` if you need PDF today.

### Source Code

Directories listed in the `[Code]` section of the config file are data sources for source code:

```ini
[Code]
myproject=~/Sources/myproject
```

```bash
note_search search "retry failed requests" --source myproject   # by text and meaning
note_search segments --query "parse_config" --type code
note_search notes --attributes language=rust --text tokio
note_search similar "open the database" --type note,project     # leave code out
```

- Indexed are files of common programming languages plus HTML, CSS, SQL, TOML, YAML, Makefiles, Dockerfiles and Markdown. Documents, images and JSON files in these directories are not.
- Files ignored by `.gitignore`, hidden files, minified files and files over 500 KB are left out.
- Each file has the attributes `type` (`code`), `language` and `format` (the extension). Long files are split into sections, at top-level definitions where possible; results point at the line in the file.
- Nothing in these files becomes a tag, todo or link, including in Markdown files. Code files are not offered as link targets (`list-names`) and don't appear in `orphans` or the web graph.
- Embeddings are computed after the files are imported, so text search works before similarity search does. `import --watch` and `web --watch` spend up to two minutes at a time on them.
- Searches cover code like every other source. Use `--source` or `--type` to include or leave it out.

### Mail

Directories listed in the `[Mail]` section of the config file are data sources for the mails of a mail program:

```ini
[Mail]
mail=~/Library/Mail
```

Mail is only searched if you ask for it: with `--source mail`, with `in:mail` in the web page, the quick search window and Emacs, or by ticking or selecting the source there. All other searches leave it out.

```bash
note_search search "offer for the antenna" --source mail
note_search notes --source mail --query "from:jane@example.com invoice modified:<30d" --format "{updated} {title}"
note_search notes --source notes,mail --text antenna
```

- Indexed are `.emlx`, `.eml` and `.msg` files, with the [attributes of emails](#documents-and-images). Attachments are not; their names are searchable.
- Mailboxes for junk and deleted mails are left out, by their English and German names (`Junk`, `Spam`, `Trash`, `Deleted Items`, `Papierkorb`, ...).
- `import` reads only new mails and removes deleted ones. If a mailbox can't be read, it stops with an error and removes nothing. To read all mails again, run `clear --source mail` first.
- As with source code, embeddings are computed after the import. For a large mailbox that can take hours; you can stop and continue it.
- The database contains the text of the mails, unencrypted.

**Apple Mail:** macOS protects `~/Library/Mail`. Allow the program that runs the import *Full Disk Access* in System Settings > Privacy & Security: your terminal, or for a [background service](#running-as-a-macos-launchd-agent) the `note_search` binary (again after each update of it). Only mails that Mail has downloaded are found; see *Download Attachments* in the account's settings.

**Outlook (Windows):** Outlook keeps its mails in a database, so [`windows/export-outlook.ps1`](windows/export-outlook.ps1) saves them as files first. Run it again, e.g. daily with the Task Scheduler, to add new mails and remove deleted ones:

```powershell
powershell -ExecutionPolicy Bypass -File export-outlook.ps1 C:\Users\me\outlook-mail
```

Then add that directory to `[Mail]` (in WSL `outlook=/mnt/c/Users/me/outlook-mail`). The files include the attachments, so they need about as much space as the mailbox. The script needs the classic Outlook; the "new Outlook" can't be controlled by scripts.

### Documents and Images

`import` also reads these files in the data sources, without changing them. Each becomes an entry like a note, so all searches find it by attribute, tag, text and similarity:

| Files | `type` | What is searchable |
|---|---|---|
| `.pdf`, `.docx`, `.doc` | `document` | Text (one section per PDF page or Word heading), title, author, subject, keywords |
| `.xlsx`, `.xlsm`, `.xls`, `.ods` | `spreadsheet` | Cells, one section per 50 rows, up to 10,000 rows per sheet; for `.xlsx`/`.xlsm` also title, author, subject, keywords |
| `.jpg`, `.png`, `.tif`, `.heic`, `.webp` | `image` | IPTC, XMP and EXIF metadata, not the picture itself |
| `.eml`, `.emlx` (Apple Mail), `.msg` (Outlook) | `mail` | Text, subject, sender, recipients, names of the attachments |

```bash
note_search notes --attributes type=image,city=Bergen   # by metadata
note_search notes --tags harbour                        # by keyword
note_search search "detection threshold"                # by text and meaning
note_search notes --attributes from=jane@example.com    # mails by address or name, or a part of it
note_search values attr:format                          # which kinds there are
```

- Attributes: `type`, `format` (the extension), `title`, `keywords`, `created`, `updated`; documents also `author` and `subject`; images also `headline`, `caption`, `creator`, `credit`, `copyright`, `city`, `state`, `country`, `location`, `instructions`, `date_created` and `camera`. A field found in several blocks is taken from IPTC, then XMP, then EXIF.
- Emails have the attributes `title` (the subject), `from`, `to`, `cc` (names and addresses as separate values; for these three, a part is enough in all searches: `from:jane`), `attachments` and, as `created` and `updated`, the date they were sent. The content of attachments is not searchable; save an attachment as a file to index it.
- Keywords are also tags, in lowercase and with `-` for spaces. Text in a document that looks like a tag, todo or link is not treated as one.
- The file name is always searchable. It is all there is for an image without metadata or a scanned PDF without text.
- A file is skipped while a note in the same directory names it in `source:`, as `convert` writes it.
- A file that can't be read (damaged, password-protected) is reported once and indexed by name.
- Hidden directories and Office lock files (`~$...`) are ignored.
- PDF text is read with poppler's `pdftotext` if installed (`brew install poppler` / `apt install poppler-utils`), else with a simpler built-in reader. `.doc` files need `textutil` (part of macOS) or LibreOffice.

### Import Markdown Files

Parse a directory of markdown files and store the extracted data:

``` bash
# Import markdown files to default database
note_search import --input ./my_notes

# Import using environment variable (if NOTE_SEARCH_DIR is set)
note_search import

# Import to specific database
note_search -d my_database.sqlite import --input ./my_notes

# Import to a different output database
note_search import --input ./my_notes --output ./other_database.sqlite

# Show a progress bar with percentage of documents imported
note_search import --input ./my_notes --progress
```

#### Watch Mode

Monitor a directory continuously and automatically import markdown files as they are added or modified:

``` bash
# Watch directory with default 60-second interval
note_search import --input ./my_notes --watch

# Watch with custom interval (e.g., check every 10 seconds)
note_search import --input ./my_notes --watch --interval 10

# Watch with specific database
note_search -d my_database.sqlite import --input ./my_notes --watch
```

In watch mode:

- Performs an initial import of all existing markdown files
- Monitors the directory at the specified interval for:
  - **New files**: Automatically imported when added to the directory
  - **Modified files**: Re-imported when file content changes (mtime is checked)
- Old content is replaced with new content when files are modified
- Shows timestamps when imports/updates occur
- Press Ctrl+C to stop watching

**Example workflow:**

``` bash
# Start watching your notes directory
note_search import --input ~/notes --watch --interval 30

# In another terminal, add or edit files...
echo "- [ ] New task" >> ~/notes/todo.md
# Watch mode will detect the change and update the database automatically
```

#### Running as a systemd User Service

To keep `note_search import --watch` running in the background across logins/reboots on Linux, a systemd user unit is provided in `note_search_cli/systemd/`.

1. **Install the binary** (if not already done):

    ``` bash
    cargo install --path note_search_cli
    ```

2. **Copy the unit file**:

    ``` bash
    mkdir -p ~/.config/systemd/user
    cp note_search_cli/systemd/note-search-watch.service ~/.config/systemd/user/
    ```

3. **Create the environment file** it reads `NOTE_SEARCH_DIR`/`NOTE_SEARCH_DATABASE` from:

    ``` bash
    mkdir -p ~/.config/note_search
    cp note_search_cli/systemd/watch.env.example ~/.config/note_search/watch.env
    # Edit ~/.config/note_search/watch.env: set NOTE_SEARCH_DIR to your notes directory
    # (NOTE_SEARCH_DATABASE and NOTE_SEARCH_CONFIG are optional).
    ```

4. **Enable and start it**:

    ``` bash
    systemctl --user daemon-reload
    systemctl --user enable --now note-search-watch.service
    ```

5. **Keep it running after logout** (user services normally stop when your last session ends):

    ``` bash
    loginctl enable-linger "$USER"
    ```

**Managing the service:**

``` bash
# Check status
systemctl --user status note-search-watch.service

# Follow logs
journalctl --user -u note-search-watch.service -f

# Stop / restart
systemctl --user stop note-search-watch.service
systemctl --user restart note-search-watch.service

# Disable (stop starting on login/boot)
systemctl --user disable --now note-search-watch.service
```

Searching while the service imports works because the database uses SQLite's WAL mode, which `note_search` turns on automatically: readers never wait for the importer, and writers wait up to 5 seconds for each other before reporting "database is locked". WAL keeps two side files next to the database (`<db>-wal`, `<db>-shm`). Keep the database on a local disk, not a network share, and if a sync tool copies the folder, make it skip those files.

If `note_search` was installed somewhere other than `~/.cargo/bin` (check with `which note_search`), edit the `ExecStart=` path in `~/.config/systemd/user/note-search-watch.service` accordingly, then run `systemctl --user daemon-reload`.

#### Running as a macOS launchd Agent

macOS's per-user equivalent of a systemd `--user` service is a **LaunchAgent**: a plist in `~/Library/LaunchAgents/`, managed with `launchctl`, that launchd starts whenever you log in. A template is provided in `note_search_cli/launchd/`.

Since launchd plists can't source an environment file the way `EnvironmentFile=` does in systemd, a small wrapper script (`note-search-watch.sh`) sources `~/.config/note_search/watch.env` - the same file used by the systemd unit above - before exec'ing `note_search import --watch`.

1. **Install the binary** (if not already done):

    ``` bash
    cargo install --path note_search_cli
    ```

2. **Install the wrapper script**:

    ``` bash
    mkdir -p ~/.local/bin
    cp note_search_cli/launchd/note-search-watch.sh ~/.local/bin/
    chmod +x ~/.local/bin/note-search-watch.sh
    ```

3. **Create the environment file** (skip if you already set this up for the systemd version):

    ``` bash
    mkdir -p ~/.config/note_search
    cp note_search_cli/systemd/watch.env.example ~/.config/note_search/watch.env
    # Edit ~/.config/note_search/watch.env: set NOTE_SEARCH_DIR to your notes directory
    # (NOTE_SEARCH_DATABASE and NOTE_SEARCH_CONFIG are optional).
    ```

4. **Install the plist**. Plists can't expand `$HOME`, so substitute it in with `sed` when copying:

    ``` bash
    mkdir -p ~/Library/LaunchAgents ~/Library/Logs
    sed "s|__HOME__|$HOME|g" note_search_cli/launchd/com.note_search.watch.plist \
        > ~/Library/LaunchAgents/com.note_search.watch.plist
    ```

5. **Load and start it**:

    ``` bash
    launchctl load -w ~/Library/LaunchAgents/com.note_search.watch.plist
    ```

**Managing the agent:**

``` bash
# Check it's running (look for com.note_search.watch in the list)
launchctl list | grep note_search

# Follow logs (stdout/stderr go to separate files, not a unified journal)
tail -f ~/Library/Logs/note_search-watch.out.log ~/Library/Logs/note_search-watch.err.log

# Restart after editing the plist or watch.env
launchctl unload ~/Library/LaunchAgents/com.note_search.watch.plist
launchctl load -w ~/Library/LaunchAgents/com.note_search.watch.plist

# Stop and disable (stop starting at login)
launchctl unload -w ~/Library/LaunchAgents/com.note_search.watch.plist
```

`launchctl load -w`/`unload -w` are the classic commands and still work on current macOS; on macOS 10.13+ the modern equivalents are `launchctl bootstrap gui/$(id -u) <plist>` and `launchctl bootout gui/$(id -u)/com.note_search.watch`.

A LaunchAgent only runs while you're logged in (GUI or SSH session) - there's no direct equivalent to systemd's `loginctl enable-linger` for running before any login on a per-user basis. For an unattended Mac (e.g. a Mac mini server) that needs this running with nobody logged in at all, a **LaunchDaemon** (`/Library/LaunchDaemons/`, installed system-wide with `sudo`, using the `UserName` key to run as your user) is the correct tool instead - out of scope here, but the same plist works as a starting point.

**Troubleshooting: `Operation not permitted` in the error log, or `launchctl print ... | grep "last exit code"` shows `126`**

This means launchd could spawn `note-search-watch.sh` but something inside it couldn't be executed - check with:

``` bash
log show --last 5m --predicate 'eventMessage CONTAINS "note-search-watch"'
```

If that shows `Sandbox: bash(...) deny(1) file-read-data <path>`, the cause is that some part of your home directory - commonly `~/.cargo` or `~/.local` - is a **symlink onto a different volume** (e.g. an external/secondary disk). This is common if you've relocated large caches/toolchains off your boot drive. `chmod`/`xattr` can't fix it: macOS's background-process sandbox unconditionally refuses to read files from a non-boot volume when spawned by launchd, even though the exact same file executes fine from an interactive Terminal.

Fix: install the binary and wrapper script together under a directory that's guaranteed to be on the boot volume, e.g. `~/Library/note_search/` (no `sudo` needed - it's a normal user-owned path under `~/Library`, which is never redirected):

``` bash
mkdir -p ~/Library/note_search
cp target/release/note_search ~/Library/note_search/
cp note_search_cli/launchd/note-search-watch.sh ~/Library/note_search/
chmod +x ~/Library/note_search/note_search ~/Library/note_search/note-search-watch.sh
```

The wrapper script looks for a `note_search` binary next to itself first, so no further changes are needed there. Then point the plist at the new script location and reload:

``` bash
sed -i '' 's|.*/note-search-watch.sh</string>|\t\t<string>'"$HOME"'/Library/note_search/note-search-watch.sh</string>|' \
    ~/Library/LaunchAgents/com.note_search.watch.plist
launchctl unload ~/Library/LaunchAgents/com.note_search.watch.plist
launchctl load -w ~/Library/LaunchAgents/com.note_search.watch.plist
```

Confirm it's running: `launchctl print gui/$(id -u)/com.note_search.watch | grep state` should say `state = running`.

#### Directory Structure

When importing, the tool preserves the directory structure relative to the input directory. Files in subdirectories will have their relative path included in the filename stored in the database.

For example, if your directory structure is:

```
my_notes/
├── todo.md
├── projects/
│   └── ideas.md
└── archive/
    └── 2024/
        └── old_todo.md
```

After importing with `note_search import --input ./my_notes`, the database will contain:

- `todo.md`
- `projects/ideas.md`
- `archive/2024/old_todo.md`

This allows you to search within specific subdirectories:

``` bash
# Search for todos in the projects directory
note_search --text "projects/" --list

# Search for todos in archive
note_search --text "archive/" --open
```

#### Supported Markdown Format

The tool recognizes:

- **YAML frontmatter** (between `---` markers)
- **TODO entries** as checkbox items: `- [ ]` (open) or `- [x]` (closed)
- **Tags**: Extracted from `#tag` format or `tag: TAG` format. Tags must consist only of letters (`A-Z`, `a-z`), German umlauts (`äöüÄÖÜß`), forward slashes (`/`), or underscores (`_`), and the `#` symbol must be at the beginning of the line or preceded by a whitespace character.
- **Priority**: Extracted from `priority: A` format
- **Due dates**: Extracted from `due: 20260101` format (YYYYMMDD)
- **Created dates**: Extracted from `created: 2026-03-27` format (YYYY-MM-DD) for date range filtering
- **Links**: Markdown links `[text](url)` and wiki-style links `[[Page]]`

Example markdown:

``` markdown
---
title: Project Notes
author: John Doe
created: 2026-03-27
---

# My Project

- [ ] Implement feature priority: A due: 20260101 #feature
- [x] Fix bug #bug
- [ ] Review documentation #docs
```

### Search Examples

#### Todo Search Examples

Search for todos with specific tags:

```
note_search todos --tags feature,documentation
```

Search for todos due before a certain date:

```
note_search todos --due-date 20260315
```

Search for todos from notes created today:

```
note_search todos --date-range today
```

Search for todos from notes created this week with specific tags:

```
note_search todos --date-range this_week --tags urgent
```

Search for todos from notes created within a custom date range:

```
note_search todos --start-date 20260101 --end-date 20260331 --open
```

Search for open todos with specific text:

```
note_search todos --open --text "login"
```

Search for todos with specific attributes:

```
note_search todos --attributes type=meeting,author=Stefan_Harbeck
```

Show tags and links in output:

```
note_search todos --tags feature --format "{tags} - {text}"
```

Search for todos in notes mentioning "architecture" in the body:

```
note_search todos --search-body architecture --open
```

Search for todos in notes discussing "API design":

```
note_search todos --search-body "API design" --tags urgent
```

#### Note Search Examples

Search for notes with specific tags in frontmatter:

```
note_search notes --tags project,active
```

Search for notes created today:

```
note_search notes --date-range today
```

Search for notes created this month with specific tags:

```
note_search notes --date-range this_month --tags meeting
```

Search for notes by title text:

```
note_search notes --text "Project Alpha"
```

Search for notes with specific attributes:

```
note_search notes --attributes author=John,status=draft
```

Search for notes mentioning "architecture" in the body:

```
note_search notes --search-body architecture
```

Search for notes discussing "refactoring" in project notes:

```
note_search notes --search-body refactoring --tags project
```

Show title and todo count:

```
note_search notes --format "{title} [{todo_count} todos]"
```

Show specific document attributes in todos:

```
note_search todos --open --format "{attr:author}: {text}"
```

Combine format fields for todos:

```
note_search todos --tags bug --format "{filename}:{line_number} - {priority} {text} [{attr:participant}]"
```

Custom format with all todo fields:

```
note_search todos --format "[{due_date}] {priority}: {text} ({filename}:{line_number})"
```

List only todo file locations (useful for piping to other tools):

```
note_search todos --tags feature --list
```

List only note file locations:

```
note_search notes --tags project --list
```

Note: When using `--list` with `todos`, each file is shown only once, even if it contains multiple matching todos.

### Output Format

The `--format` option allows you to customize the output using placeholders in curly braces:

**For todos:**

- `{filename}` - The filename containing the todo
- `{line_number}` - The line number of the todo
- `{text}` - The todo text
- `{priority}` - The todo priority
- `{due_date}` - The due date
- `{tags}` - The todo tags
- `{links}` - The todo links
- `{attr:NAME}` - A specific attribute from the document header (e.g., `{attr:author}`)

**For notes:**

- `{filename}` - The filename of the note
- `{title}` - The note title
- `{todo_count}` - Number of todos in the note
- `{link_count}` - Number of links in the note
- `{links}` - The note's links
- `{attr:NAME}` - A specific attribute from the document header (e.g., `{attr:author}`)

The format string can include any text and placeholders in any order.

### Requirements

- Rust 1.70 or higher
- Cargo (included with Rust)

### Building and Running

### Development build

``` bash
# Build the project
cargo build

# Search for todos
cargo run -- todos --tags feature

# Search for notes
cargo run -- notes --tags project

# Import markdown files
cargo run -- import --input ./my_notes
```

#### Release build (optimized)

``` bash
# Build optimized release
cargo build --release

# The binary will be in ./target/release/note_search
./target/release/note_search todos --tags feature
./target/release/note_search notes --date-range this_week
./target/release/note_search import --input ./my_notes
```

#### Installation

``` bash
# Install the binary to ~/.cargo/bin (from workspace root)
cargo install --path note_search_cli

# Or from the CLI directory
cd note_search_cli && cargo install --path .

# Now you can use note_search from anywhere
note_search --help
note_search todos --help
note_search notes --help
note_search import --input ./my_notes
```

### Testing

The project includes comprehensive unit tests covering all modules:

``` bash
# Run all tests
cargo test

# Run tests with output
cargo test -- --nocapture

# Run specific test module
cargo test search_criteria::tests
cargo test query_builder::tests
cargo test markdown_parser::tests
cargo test attribute_pair::tests
```

Test coverage includes:

- **SearchCriteria**: Default values, has_any_criteria logic
- **QueryBuilder**: SQL query construction with various criteria
- **AttributePair**: Creation, equality, trimming, display
- **MarkdownParser**: Frontmatter extraction, TODO parsing, YAML conversion, database operations

### Database Structure

The tool creates and searches in a SQLite database with two tables:

1. `markdown_data` - Contains document metadata including:
    - `filename` - Relative path from input directory (primary key)
    - `created` - Creation date, from the `created` frontmatter field (YYYYMMDD)
    - `updated` - Last update timestamp
    - `title` - Document title
    - `header_fields` - JSON string of YAML frontmatter
    - `links` - JSON array of document-level links
    - `body` - Full markdown body content (excluding frontmatter)
    - `tags` - JSON array of tags found in the document
    - `todo_count` and `link_count` - Summary counts
2. `todo_entries` - Contains todo items with:
    - `id` - Auto-incrementing primary key
    - `filename` - Reference to markdown_data
    - `closed` - Boolean indicating if todo is done
    - `priority` - Priority (A-Z)
    - `due` - Due date (YYYYMMDD)
    - `text` - Todo text
    - `tags` and `links` - JSON arrays
    - `line_number` - Line in the markdown file
    - `updated` - Last update timestamp

Todo items can have tags and links that are stored either directly in the todo entry or in the document's header fields.

Search support tables, kept in sync automatically (triggers for the index, one-time backfill for older databases):

- `notes_fts` / `segments_fts` - SQLite FTS5 full-text indexes over note title/body/frontmatter and segment text/breadcrumb
- `note_aliases` - each note's frontmatter `aliases` plus its filename stem, for link resolution
- `segments`, `segment_tags`, `segment_links`, `segment_attributes` - header-anchored sections and their cascaded tags/links/attributes; `segments.embedding` holds one or more concatenated chunk vectors

### Project Structure

This is a two-crate Cargo workspace (see `Cargo.toml`):

- `note_search_cli/` - the `note_search` binary crate
  - `src/main.rs` - CLI argument parsing (`clap`) and dispatch into `note_search_core::commands::*`
  - `completions/_note_search` - Zsh completion script
  - `completions/note_search.bash` - Bash completion script
  - `man/note_search.1` - Manual page
  - `systemd/note-search-watch.service` - systemd user unit for `import --watch` (Linux)
  - `launchd/com.note_search.watch.plist`, `launchd/note-search-watch.sh` - launchd LaunchAgent for `import --watch` (macOS)
- `note_search_core/` - the `note_search` library crate with all parsing, database, and search logic
  - `src/lib.rs` - Library module exports
  - `src/commands/` - One handler module per subcommand (`search.rs`, `import.rs`, `agenda.rs`, `convert.rs`, `linker.rs`, `jira.rs`, `browser_history.rs`, `backlinks.rs`, `metadata.rs`, `list_names.rs`, `info.rs`, `export.rs`, `segments.rs`, `similar.rs`, `hybrid.rs`, `orphans.rs`, `reconvert.rs`, `clear.rs`, `create_note.rs`, `mapping.rs`, `args.rs`)
  - `src/markdown_parser.rs` - Markdown parsing, database schema, and import
  - `src/query_parser.rs` - Parser for the Obsidian-like `--query` DSL
  - `src/search_criteria.rs` - Normalized search criteria struct
  - `src/query_builder.rs` - SQL query builder
  - `src/attribute_pair.rs` - Attribute key-value pairs
  - `src/database_service.rs` - Shared database access layer used by both the CLI and the web server
  - `src/jira.rs` - JIRA API integration
  - `src/document_parser.rs` - Indexing of PDF, Word, Excel and image files
  - `src/email_reader.rs` - `.eml`, `.emlx` and `.msg` files and mailboxes for indexing
  - `src/image_metadata.rs` - IPTC, XMP and EXIF metadata of images
  - `src/converter.rs` - Web page / document / email / message to markdown conversion
  - `src/web/` - Embedded `axum` web server (dashboard + JSON API)
- `lua/note_search/` - Neovim plugin (Snacks picker integration); see `NEOVIM.md`
- `emacs/note-search.el` - Emacs port of the Neovim plugin (consult pickers); see `EMACS.md`
- `windows/export-outlook.ps1` - Saves the mails of Outlook as files for indexing; see [Mail](#mail)
- `Cargo.toml` - Workspace manifest

### Dependencies

Core crate (`note_search_core`):

- `rusqlite` - SQLite database driver with bundled SQLite
- `clap` - Command-line argument parsing with subcommand support
- `chrono` - Date and time handling
- `serde`, `serde_json`, `serde_yaml` - Serialization
- `yaml-rust2` - YAML frontmatter parsing
- `regex` - Pattern matching for todo extraction
- `walkdir` - Directory traversal
- `reqwest` - HTTP client (JIRA API, web page/GitHub/Reddit conversion)
- `scraper`, `html2md` - HTML parsing and HTML-to-markdown conversion
- `docx-rs`, `lopdf` - `.docx` and `.pdf` document conversion
- `calamine`, `zip` - Spreadsheets and Office document properties
- `kamadak-exif` - EXIF metadata of images
- `mail-parser`, `msg_parser` - `.eml` and Outlook `.msg` conversion
- `url` - URL parsing
- `dirs` - Platform config/data directory lookup
- `strsim` - String similarity (entity-name matching for `linker`)
- `base64` - Encoding (JIRA API auth)
- `tokio`, `axum` - Async runtime and web server
- `ini` - INI parsing for the attribute mapping config

CLI crate (`note_search_cli`) additionally depends on `clap` and `tokio` directly, plus `note_search_core`.

## Workflow Example

1. **Import your notes**:

    ``` bash
    note_search import --input ~/notes
    ```

2. **Search for open todos**:

    ``` bash
    note_search todos --open
    ```

3. **Find high priority todo items**:

    ``` bash
    note_search todos --priority A --open
    ```

4. **Search todos by tags**:

    ``` bash
    note_search todos --tags urgent,bug --open
    ```

5. **Find recent todos**:

    ``` bash
    note_search todos --date-range this_week --open
    ```

6. **Search for notes by tags** (searches in frontmatter):

    ``` bash
    note_search notes --tags project,active
    ```

7. **Find notes created recently**:

    ``` bash
    note_search notes --date-range this_month
    ```

8. **Re-import after making changes** (updates existing entries):

    ``` bash
    note_search import --input ~/notes
    ```

9. **Import JIRA issues** (requires JIRA_SERVER and JIRA_API_TOKEN env vars):

    ``` bash
    note_search jira "assignee = currentUser() AND status != Done"
    ```

### Manual Page

A comprehensive manual page is available in `note_search_cli/man/note_search.1`. To view it:

``` bash
man note_search_cli/man/note_search.1
```

To install the man page system-wide:

``` bash
sudo cp note_search_cli/man/note_search.1 /usr/local/share/man/man1/
sudo mandb  # Update man database
```

### Shell Completions

#### Generated (recommended)

`note_search completions <SHELL>` generates a completion script from the CLI definition, so it always covers every subcommand and flag. Supported shells: `bash`, `zsh`, `fish`, `elvish`, `powershell`.

``` bash
# Add to your ~/.zshrc (or ~/.bashrc with "bash"):
eval "$(note_search completions zsh)"
```

The hand-written scripts below offer smarter value suggestions for some options but only cover the older subcommands.

#### Bash

Bash completion script is available in `note_search_cli/completions/note_search.bash`. To install:

**Option 1: System-wide installation (Linux)**

``` bash
sudo cp note_search_cli/completions/note_search.bash /etc/bash_completion.d/note_search
```

**Option 2: User installation**

``` bash
# Add to your ~/.bashrc:
source /path/to/note_search_cli/completions/note_search.bash
```

**Option 3: Homebrew (macOS)**

``` bash
cp note_search_cli/completions/note_search.bash $(brew --prefix)/etc/bash_completion.d/
```

After installation, restart your shell or run:

``` bash
source ~/.bashrc  # or source your config file
```

#### Zsh

Zsh completion script is available in `note_search_cli/completions/_note_search`. To install:

**Option 1: System-wide installation**

``` bash
sudo cp note_search_cli/completions/_note_search /usr/local/share/zsh/site-functions/
# Or copy to your fpath directory
```

**Option 2: User installation**

``` bash
mkdir -p ~/.zsh/completions
cp note_search_cli/completions/_note_search ~/.zsh/completions/
# Add to your ~/.zshrc:
# fpath+=(~/.zsh/completions)
```

**Option 3: Direct sourcing in .zshrc**

``` bash
# Add to your ~/.zshrc:
source /path/to/note_search_cli/completions/_note_search
```

After installation, restart zsh or run:

``` bash
exec zsh
```

#### Available Completions

Both completion scripts provide:

- Tab completion for: `todos`, `notes`, `import`, `clear`, `values`, `attributes`, `backlinks`, `help` (newer commands — `agenda`, `convert`, `linker`, `jira`, `jira-issue`, `browser-history`, `web`, `list-names`, `info`, `create-note` — aren't wired into the completion scripts yet)
- Smart completions for subcommand-specific options:
  - `--sort` suggests relevant fields (e.g., `due_date` and `priority` only for todos)
  - `--date-range` suggests all date range options (today, yesterday, this_week, etc.)
  - `--priority` suggests A, B, C for todos
- Date suggestions in YYYYMMDD format for date options
- Directory completion for `--input`
- File completion for `--database` (*.sqlite) and markdown files
- Attribute completion suggestions for `--attributes`
