# Emacs Integration

`emacs/note-search.el` is the Emacs port of the Neovim plugin in `lua/note_search`. It calls the
`note_search` binary and uses [consult](https://github.com/minad/consult) for pickers with live
preview. Evil is optional (keys below assume Evil with `SPC` leader and `,` local leader).

## Installation

Emacs 30+ can install it straight from GitHub:

```elisp
(use-package note-search
  :vc (:url "https://github.com/snharbec/note_search" :lisp-dir "emacs" :rev :newest)
  :demand t
  :config (note-search-mode 1))
```

Update with `M-x package-vc-upgrade`. `:rev :newest` takes the latest commit (the repo has no
release tags). From a local checkout instead, replace `:vc ...` with
`:ensure nil :load-path "/path/to/note_search/emacs"`.

`note-search-mode` turns on `note-search-markdown-mode` in every markdown buffer. Bind the commands
yourself (see the suggested keys below).

The notes directory is `note-search-notes-directory`, else `$NOTE_SEARCH_DIR`, else
`~/.local/share/notes`. The database is `note-search-database`, else whatever `note_search` uses
(`$NOTE_SEARCH_DATABASE`). On macOS GUI Emacs, copy these variables from the shell with
`exec-path-from-shell`.

Results can be documents and images too: PDFs and images open in Emacs, Office files
and emails in the application the system uses for them.

## Commands and suggested keys

These mirror the Neovim plugin's `<leader>n` keys.

| Key | Command | What it does |
| --- | --- | --- |
| `SPC n /` | `note-search-search` | The main search: type words, or select text first, and get the best matching sections as you type, with the words highlighted. Further matches of the same note are indented below its first one. Up to three words find sections that contain them all (or any, if none has all); from four words on, any word counts, and with `EMBEDDING_MODEL` the meaning too. Takes filters (see below); `C-c ?` shows the syntax. `C-o` note actions |
| `SPC n t` | `note-search-daily` | Today's daily note |
| `SPC n T` | `note-search-day-note` | Daily note for a date |
| `M-x` | `note-search-same-day` | The daily note another machine wrote on the day of this one (see "Notes From Several Computers" in `README.md`) |
| `M-x` | `note-search-conflicts` | Compare a file with the copy Syncthing made after a conflict |
| `SPC n n` | `note-search-open-note` | Pick a note, recently changed first. Each typed word must match (any order with orderless) the path, title, `#tag`, `@link` or a frontmatter field like `type:project`. Takes the filters of the main search too, such as `in:jira` (see below); `TAB` completes them and `C-c ?` shows the syntax. The preview highlights the words. `C-o` (embark): `i` insert link, `o` open in other window, `b` backlinks. `C-s` toggles between this picker and `note-search-segments`, keeping the input. `C-M-i` completes `#tag`, `@note` and the value after `attr:` (`type:x` becomes `[type:x]`, `!x` becomes `-x`; attribute values must then be complete) |
| | `note-search-find-note` | Find any note file (fd) |
| `SPC n N c/p/e/d/t` | `note-search-find-company` ... | Find a company/project/person/department/daily note |
| `SPC n P/E/C/R` | `note-search-create-project` ... | Open a project/person/company/department, or create it (`M-e` takes the typed name) |
| `SPC n p/e/c/r` | `note-search-project-note` ... | New Meeting/Note/Task note for an entity |
| `SPC n s a` | `note-search-interactive-search` | Attribute → value → optional text |
| `SPC n s .` | `note-search-repeat-search` | Repeat last attribute search |
| `SPC n s s` | `note-search-find-by-attributes` | One or more attribute → value filters → open a matching note |
| `SPC n s L` | `note-search-backlink-search` | Attribute → value → note → notes linking to it |
| `SPC n s t` | `note-search-search-by-tag` | Notes with a tag |
| `SPC n s l` | `note-search-live-search` | Search as you type |
| `SPC n L` | `note-search-list` | All notes, newest first; narrow with `@link #tag word` (all must match). `C-M-i` completes `@note`, `#tag` and `[attr:value]`; `C-o` note actions; `C-s` switches to segments |
| `SPC n S` | `note-search-segments` | Same for heading sections (segments); opens at the heading. `C-M-i` completes like `SPC n L`; `C-o` note actions (open in other window goes to the section); `C-s` switches to `note-search-open-note` |
| `SPC n b`, `SPC n s m` | `note-search-ranked-search` | Sections that best match the selected text or, without a selection, a phrase you type (keywords, plus meaning with `EMBEDDING_MODEL` from four words on); for when you don't know the exact words |
| `SPC n s S` | `note-search-similar` | Notes closest in meaning to the current note, best first (needs `EMBEDDING_MODEL`) |
| `SPC n s c` | `note-search-similar-section` | Same, but compares only the heading section at point |
| `SPC n s b` | `note-search-search-body` | Text in note bodies |
| `SPC n s B` | `note-search-search-backlinks` | Notes linking to the `[[link]]` at point |
| `SPC n s R` | `note-search-references` | Notes linking to the current note |
| `SPC n s x` | `note-search-interactive-todo` | Open todos by attribute → value → text |
| `SPC n s r/d/w/4` | `note-search-search-recent` ... | Notes created recently / today / this week / last 4 weeks |
| `SPC n f s` | `note-search-select-sources` | Choose the data sources searches cover (see below) |
| `SPC n f t` | `note-search-select-types` | Choose the types searches show, such as `project`, `document` or `image` |
| `SPC n s f` | `note-search-search-files` | Find a file in the notes directory |
| `SPC n l` | `note-search-replace-links` | Turn note names in the buffer into `[[links]]` |
| `SPC n A` | `note-search-agenda` | Agenda buffer (a number or `C-u` in front hides the summary) |
| `SPC n a` | `note-search-agenda-current` | Agenda for the current note |
| `SPC n g` | `note-search-agenda-jump` | Agenda: open the todo on this line |
| `SPC n D` | `note-search-agenda-done` | Agenda: mark the todo on this line done |
| `SPC n i` | `note-search-info-toggle` | Side panel with the note's fields, tags, links, open todos and backlinks; follows the note you edit. `RET` opens a link/backlink/todo, `g` refreshes, `q` closes |
| `SPC n B` | `note-search-backlinks-toggle` | Show or hide the sections of other notes that link to this one, at the end of the buffer (shown automatically on open, see below). `RET` on a line opens that line of the linking note |
| `SPC n o` | `note-search-open-page` | Open a note by name; link targets without a note are offered too and open as an empty page that shows only its backlinks |
| `SPC n v` | `note-search-export` | Export the note to styled HTML (`note_search export`) and open it; a number or `C-u` in front picks pdf/docx/odt/html via pandoc. Output goes to the temp directory |
| `SPC n V` | `markdown-live-preview-mode` | Live preview; set `markdown-command` to `pandoc -f markdown+wikilinks_title_after_pipe -t html --standalone --quiet` so `[[links]]` render |
| `SPC n q` | `note-search-quick-capture` | Capture buffer; saving (`:w`, `C-s`, `C-c C-c`) appends it to today's daily note, with a `Created:` line holding the time and a link to the file you started from (`[[note]]`, or a path link for other files) |
| `SPC n h` | `note-search-daily-subnote` | Asks for a title, then opens a buffer for the content; saving (`:w`, `C-s`, `C-c C-c`) appends `### TITLE` (plus the `[[links]]`/`#tags` of title and content), a `[time:: HH:MM]` line and the content to today's daily note's Yournal section, like smarthistory's create-note dialog. `C-c C-k` discards |
| `SPC n j` | `note-search-document-to-link` | URL or JIRA key at point → download as note, replace with `[[link]]` |
| `SPC n x` | `note-search-exec-toggle` | Run ```` ```exec ```` blocks, or remove their output |

In `note-search-list` and `note-search-segments`, typing after `@` completes note names and typing
after `#` completes tags (with Corfu the popup appears on its own; otherwise press `C-M-i`). A
name that `@` cannot hold, such as one with spaces, is inserted as `[[name]]`.

### Filters in the main search

`note-search-search` takes filters anywhere in the input, for example `ssh key #macos in:jira`:

| Filter | Limits the results to |
| --- | --- |
| `#tag` | sections with the tag |
| `@note`, `@my_note` | sections that link to the note; `_` also stands for a space (or write `[[my note]]`) |
| `in:jira`, `in:notes,jira` | these data sources, instead of the selected ones |
| `type:meeting`, `type:mail,document` | these types, instead of the selected ones |
| `status:done`, `status:open,done`, `people:alex_k` | notes with one of these values of any other attribute. Only names of attributes count, so `std::string` is text, as is anything in quotes (`"status:done"`) |
| `modified:<7d`, `created:2026-12`, `due:last_week` | notes with this time, see [Syntax Elements](README.md#syntax-elements) |

All filters must match. Without other words they list the matching notes, newest first. `TAB`
completes the values, and after a single `:` the names of the attributes. `C-c ?` shows or hides a help
window with the syntax, the keys and your sources and types. Selected text is searched as plain
words: `#`, `@` and `[[ ]]` in it do not become filters.

### Result lists

- `note-search-open-note` shows title, type, folder and date. Path, tags, links and fields are hidden
  but still match; one that matched is shown in place of the folder, or after the date in a wide
  window.
- `note-search-search` shows title, heading, text and, at the right edge, the folder. Markup is left
  out, and the text starts where a typed word is visible. With `EMBEDDING_MODEL`, the dimmed number
  in front is the similarity in meaning (at most 1.00). It doesn't decide the order alone, as
  matching words count too, and is missing for searches of up to three words and for sections that are only a heading.
- Notes without a title of their own show their file name in readable form, JIRA issues the summary
  from their first heading, which `note-search-open-note` also searches.

### Links in notes

`RET` in evil's normal state (`markdown-do`) and `C-c C-o` on a `[[link]]` open the note of that
name from anywhere in the notes directory; case does not matter and `_` equals a space. This needs
`markdown-enable-wiki-links`. Links in the frontmatter, such as `- "[[Alex K]]"` below `people:`,
are highlighted and can be followed too, which markdown-mode alone does not do.

The same filters work in `note-search-open-note`. There, part of a tag, note name or type is enough,
as is part of the value of any other frontmatter field in `key:value`, and `!` in front negates a word or filter other
than `in:`.

### Sources and types

`note-search-select-sources` and `note-search-select-types` limit all searches (notes, todos,
segments, best matches) until you change them again. Separate several choices with commas; `*all*`
removes the limit. Mail (the config's `[Mail]` sources) is only searched if it is chosen. Prompts show what is active: `Note [jira; document, image]: `.

With a prefix argument, a search first asks for the sources and searches those just this
once; the selected sources stay as they are. That works for all commands above that search notes,
sections or todos by content, attribute, tag, link or date. In evil, type any number except 0 before
the key, for example `4 SPC n /`; elsewhere use `C-u`.

In `note-search-search`, `note-search-open-note`, `note-search-list`, `note-search-segments` and
`note-search-live-search`, `C-c s` (sources) and `C-c t` (types) change it without losing the
input; after a prefix argument that changes only the current search. To start with a limit, set `note-search-sources` or `note-search-result-types`.

The agenda, backlinks in the note, the info panel and commands that look for files
(`note-search-find-...`) are not limited. Types need a `note_search` with the `--type` option.

Without a default key: `note-search-browser-history` (import browser history).

### Inserting links (markdown buffers)

| Normal (`, n …`) | Insert (`/…`) | Inserts a link to |
| --- | --- | --- |
| `, n p` | `/p` | a project |
| `, n e` | `/e` | a person |
| `, n c` | `/c` | a company |
| `, n D` | `/D` | a department |
| `, n t` | `/t` | a daily note |
| `, n n` | `/n` | any note |
| `, n d` | `/d` | a note changed today |
| `, n w` | `/w` | a note changed this week |
| `, n 4` | `/4` | a note changed in the last 4 weeks |
| `, n f` | `/f` | the file a typed note was started from |
| `, n b` | `/b` | the lines selected when a typed note was started (as a code block) |

In insert state, `/` waits `note-search-insert-timeout` (0.6 s) for the next key; any other key
(or no key) types a plain `/`. Typing `@` followed by the start of any word of a note name offers completion that inserts
`[[name]]`: `@smith` finds `alice smith`, shown as `smith (alice smith)`. Only notes of
the selected sources (`SPC n s o`, `note-search-sources`) are offered, and no source code files.
Typing `#` completes the tags of the selected sources, except in code blocks.

### Backlinks in the note

Opening a note (or following a `[[link]]` to a note that doesn't exist yet) adds a read-only
"Linked from N sections" part to the end of the buffer: each heading section of another note
whose own text links here, with its location (`file › heading:line`). `RET` (or `mouse-2`) on
a line opens the linking note at that line. The part is never written to the file and doesn't
mark the buffer modified; a page that only has backlinks creates no file until you type
something and save. It reflects the database, so it changes after the
next import (or with `web --watch`); `note-search-backlinks-toggle` twice re-reads it. Turn
it off with `note-search-backlinks-inline`.

### On save

- Generated exec output is removed before saving (as in Neovim).
- An `updated:` line in the YAML frontmatter is set to the current time
  (`note-search-frontmatter-update`, `note-search-frontmatter-format`).

## Options

`M-x customize-group RET note-search` lists them: note types and subtypes, templates directory,
date format, `fd` command, exec auto-run (`note-search-exec-auto-execute`, off by default), the
insert trigger key and its key table.

## Tests

```bash
emacs -Q --batch --eval '(package-initialize)' -L emacs -l emacs/note-search-test.el -f ert-run-tests-batch-and-exit
```
