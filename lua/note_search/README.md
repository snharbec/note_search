# Lua note_search plugin

A Neovim plugin for organizing notes by entity types: People, Projects, Companies, and Departments.

## Features

- **Entity-based organization**: Create and manage notes for People, Projects, Companies, and Departments
- **Daily journals**: Automatic daily note creation with date-based folder structure
- **Quick search and creation**: Fuzzy search to find or create new entities
- **Smart link insertion**: Insert wiki-style links to entities directly while typing
- **Template support**: Customizable templates for different note types
- **Subtypes**: Create meeting notes, task notes, and general notes for each entity
- **Backlinks**: Find all notes that reference the current note
- **Flexible search**: Multiple search methods including tag, body, and TODO search
- **Frontmatter timestamp**: Automatically maintain an `updated` attribute in YAML frontmatter on save

## Installation

``` lua
-- Using lazy.nvim
{
  "snharbec/note_search",
  lazy = false,
  ft = "markdown",
  dependencies = {
    "folke/snacks.nvim",
  },
  opts = {
    notes_dir = vim.fn.expand(vim.env.NOTE_SEARCH_DIR or "~/.local/share/notes"),
    templates_dir = vim.fn.expand(vim.env.NOTE_SEARCH_DIR or "~/.local/share/notes") .. "/templates",
    find_command = "fd",
    keymap_group = "<leader>n",
    insert_group = "/",
  },
}
```

**Required dependencies:**

- `folke/snacks.nvim` - Picker interface
- `fd` or `fzf` - File search (fd recommended)

## Configuration

``` lua
require("note_search").setup({
  -- Directories
  notes_dir = "~/.local/share/notes",
  templates_dir = "~/.local/share/notes/templates",
  
  -- Keybindings
  keymap_group = "<leader>n",  -- Normal mode prefix
  insert_group = "/",          -- Insert mode trigger
  
  -- Search
  find_command = "fd",         -- Or "fzf"
  
  -- Markdown exec blocks
  exec = {
    auto_execute = true,        -- Auto-run exec blocks on buffer load
    output_marker = "<!-- exec-output -->",
  },
  
  -- Frontmatter handling
  frontmatter = {
    enabled = true,              -- Maintain "updated" attribute on save (default: true)
    format = "%Y-%m-%d %H:%M:%S", -- Timestamp format for the "updated" attribute
  },

  -- Backlinks shown in the note
  backlinks = {
    enabled = true,              -- Show them when a note is opened
    max_lines = 8,               -- Text lines shown per linking section
  },
  
  -- Note types
  types = {
    daily = {
      name = "daily",
      dir = "daily",
      subdir = "%Y/%b",
      template = "daily.md",
      day_prefix = true,
      create = "t",
      link = "t",
    },
    note = {
      name = "note",
      dir = "note",
      template = "note.md",
      create = "n",
      link = "N",
    },
    person = {
      name = "person",
      dir = "person",
      template = "person.md",
      has_subtypes = true,
      create = "e",
      link = "p",
    },
    project = {
      name = "project",
      dir = "project",
      template = "project.md",
      has_subtypes = true,
      create = "p",
      link = "p",
    },
    company = {
      name = "company",
      dir = "company",
      template = "company.md",
      has_subtypes = true,
      create = "c",
      link = "c",
    },
    department = {
      name = "department",
      dir = "department",
      template = "department.md",
      has_subtypes = true,
      create = "a",
      link = "d",
    },
  },
  
  -- Subtypes for entities
  subtypes = {
    Meeting = {
      template = "meeting.md",
      add_type = true,
      day_prefix = true,
    },
    Note = {
      template = "note.md",
      add_type = true,
      day_prefix = true,
    },
    Task = {
      template = "task.md",
      add_type = true,
      day_prefix = false,
    },
  },
})
```

## Keybindings

### Normal Mode

**Open Notes:**

- `<leader>nt` - Open today's daily note
- `<leader>nn` - Open any note picker
- `<leader>Nnc` - Open company picker
- `<leader>Nnp` - Open project picker
- `<leader>Nne` - Open person picker
- `<leader>Nnd` - Open department picker
- `<leader>Nnt` - Open daily note picker
- `:NoteSameDay` - Open the daily note another machine wrote on the day of this one
- `:NoteConflicts` - Compare a file with the copy Syncthing made after a conflict

**Search and Create Entities:**

- `<leader>nP` - Project search/create (Alt-e to create new)
- `<leader>nE` - Person search/create (Alt-e to create new)
- `<leader>nC` - Company search/create (Alt-e to create new)
- `<leader>nA` - Department search/create (Alt-e to create new)

**Create Notes for Entities:**

- `<leader>np` - Create note for project
- `<leader>ne` - Create note for person
- `<leader>nc` - Create note for company
- `<leader>na` - Create note for department

**Advanced Search:**

- `<leader>nss` - Find a note by attributes (one or more attribute = value filters)
- `<leader>nsL` - Attribute -> value -> note -> notes linking to it
- `<leader>ns.` - Repeat last search
- `<leader>nst` - Search by tag
- `<leader>nsl` - Live fuzzy search
- `<leader>nsm` - Best-match search over sections (keywords + meaning)
- `<leader>nst` - Search note body
- `<leader>nsx` - Search TODOs

**Backlinks:**

- `<leader>nb` - Pick a section linking to this note and jump to it
- `<leader>nB` - Show/hide the backlinks under the note
- `<leader>no` - Open a page by name, including link targets without a note

### Insert Mode

**Link Insertion (press `.` then):**

- `.p` - Insert link to project `[[project_name]]`
- `.e` - Insert link to person `[[person_name]]`
- `.c` - Insert link to company `[[company_name]]`
- `.d` - Insert link to department `[[department_name]]`
- `.t` - Insert link to daily note
- `.f` - Insert link to last file
- `.b` - Insert selected text as code block

## Commands

```
:NoteType <type>              -- Search/create entity
:NoteTypeNote <type> [subtype] -- Create note for entity
:NoteTypeInsertLink <type>    -- Insert link to entity
:NoteTypeInsertFile           -- Insert link to last file
:NoteTypeInsertBlock          -- Insert selection as code block
:NoteBacklinks                -- Show notes linking to current file
:NoteBacklinksPick            -- Pick a section linking here and jump to it
:NoteBacklinksToggle          -- Show/hide the backlinks under the note
:NoteOpenPage [name]          -- Open a note, or an empty page for a linked-only name
:NoteSearchRanked [phrase]    -- Sections that best match a phrase (keywords + meaning)
```

## Backlinks in the Note

Opening a note (or a note that doesn't exist yet but is linked to) shows,
under its last line, each heading section of another note whose own text
links here: its location (`file › heading:line`) and up to
`backlinks.max_lines` lines of its text. They are virtual lines, so they
are never saved, undone or counted as a change; a linked-only page creates
no file until you type something and `:w`.

The cursor can't move into virtual lines: `<leader>nb` opens the same
sections in a picker with preview and jumps to the chosen one. The list
comes from the database, so it changes after the next import;
`<leader>nB` twice re-reads it. Uses `note_search backlinks --blocks`.

## Markdown Exec Blocks

Automatically execute code blocks marked with `exec` in markdown files:

````markdown
```bash exec
echo "This runs automatically when buffer loads"
```
```

### Configuration

```lua
require("note_search").setup({
  exec = {
    auto_execute = true,        -- Auto-run exec blocks on buffer load (default: true)
    output_marker = "<!-- exec-output -->",
  },
})
```

Set `auto_execute = false` to disable automatic execution on buffer load. You can still manually trigger with `:MarkdownExecProcess`.

### Commands

- `:MarkdownExecProcess` - Manually process all exec blocks in current buffer
- `:MarkdownExecToggle`   - Toggle exec output (execute if none, remove if present)
- `:MarkdownExecSetup`    - Enable auto-processing for current session

### Pattern Substitution

Use these patterns inside exec blocks:

| Pattern    | Description                              | Example Output    |
|------------|------------------------------------------|-------------------|
| `{{note}}` | Current note name (without `.md`)        | `meeting_notes`   |
| `{{today}}`| Today's date in YYYY-MM-DD format        | `2026-04-24`      |

### Heading Level Adjustment

When exec blocks generate markdown output with headings, the heading levels are automatically adjusted to be subsections of the last heading before the exec block:

```markdown
## Section2

```exec
echo "# Title"
```

Generated output becomes:
```markdown
### Title  
```

## Frontmatter Timestamp

When a markdown file with a YAML frontmatter section is saved, an `updated`
attribute is added (or refreshed) with the current date and time:

```markdown
---
title: Meeting notes
type: meeting
updated: 2026-07-03 14:30:00
---
```

If the file has no frontmatter, or the frontmatter is incomplete (missing the
closing `---`), the file is left untouched. The timestamp uses the format
`%Y-%m-%d %H:%M:%S` by default and can be customized via `frontmatter.format`.
Disable the feature entirely with `frontmatter = { enabled = false }`.

## Note Link Completion (@-completion)

While editing a markdown note, type `@` followed by characters to open a
completion menu of every existing note, ordered by modification time
(newest first). Picking an entry (or confirming the highlighted one with
`<C-y>`) replaces the typed `@query` with `[[NoteName]]` and parks the
cursor right after the link.

The completion is **scoped to markdown buffers** — the `@` key is mapped
buffer-locally on `FileType markdown`, so in other filetypes `@` behaves
normally (e.g. typing `user@host` in a Lua script).

The note list is populated from `note_search notes --list --sort modified`
and cached in the background. The cache is refreshed automatically after
each markdown buffer save, so new notes show up in completion without
manual refresh.

Examples:

| Typed         | Result                       |
| ------------- | ---------------------------- |
| `@Aug`        | -> `[[Augen]]` (newest Aug…) |
| `@han<Tab>`   | -> `[[han_solo_2026]]`       |
| `@Neo<C-y>`   | -> `[[Neo4j-migration]]`     |

Notes:

- The completion only fires when the `@` sits at the start of a line or
  follows whitespace/punctuation; typing `user@host` does not trigger it.
- Typing a non-word character (e.g. space) ends the completion session so
  it doesn't shadow later edits.
- During the session `completeopt` is overridden to
  `menu,noinsert,noselect,menuone` so the menu shows candidates without
  auto-inserting the first match as you keep typing. The previous value
  is restored once the session ends.

## Note Organization

```
~/.local/share/notes/
├── daily/
│   └── 2026/
│       └── Apr/
│           └── 2026-04-05.md
├── note/
│   └── random_ideas.md
├── person/
│   └── john_doe/
│       ├── 2026-04-05-meeting.md
│       └── task-follow_up.md
├── project/
│   └── website_redesign/
│       └── 2026-04-05-meeting.md
├── company/
│   └── acme_corp/
│       └── 2026-04-05-note.md
├── department/
│   └── engineering/
│       └── 2026-04-05-meeting.md
└── templates/
    ├── daily.md
    ├── note.md
    ├── person.md
    ├── project.md
    ├── company.md
    ├── department.md
    ├── meeting.md
    └── task.md
```

## Templates

Use the following variables in your templates:

| Variable        | Description                        |
| --------------- | ---------------------------------- |
| `{{date}}`      | Full date: "Monday, April 5, 2026" |
| `{{time}}`      | Current time: "14:30:00"           |
| `{{today}}`     | Today's date: "2026-04-05"         |
| `{{tomorrow}}`  | Tomorrow's date: "2026-04-05"      |
| `{{yesterday}}` | Yesterday's date: "2026-04-05"     |
| `{{month}}`     | Month name: "April"                |
| `{{year}}`      | Year: "2026"                       |
| `{{title}}`     | Note title                         |
| `{{name}}`      | Lowercase name without spaces      |
| `{{type}}`      | Entity type                        |
| `{{ref}}`       | Entity reference with underscores  |
| `{{refname}}`   | Entity reference with spaces       |
| `{{cursor}}`    | Cursor position marker             |

## Quick Start

1. Install the plugin and dependencies
2. Create your templates directory
3. Press `<leader>nt` to open today's daily note
4. Press `<leader>nP` to search/create a project
5. Use `.` in insert mode to add links to entities

## Tips

- Use `:NoteBacklinks` to find related notes
- Customize `keymap_group` and `insert_group` to change keybindings
- Set `NOTE_SEARCH_DIR` environment variable to override note directories
