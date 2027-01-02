;;; note-search.el --- Notes, todos and agenda via the note_search CLI -*- lexical-binding: t; -*-

;; Author: Stefan Harbeck
;; Version: 0.1.0
;; Package-Requires: ((emacs "29.1") (consult "1.0"))
;; Keywords: outlines, hypermedia, convenience
;; URL: https://github.com/snharbec/note_search

;;; Commentary:

;; Emacs port of the Neovim plugin in lua/note_search.  It shells out to the
;; `note_search' binary and uses consult for pickers (with live preview).
;;
;; Features:
;; - Typed notes (daily, note, person, project, company, department) created
;;   from templates in NOTE_SEARCH_DIR/templates, plus subtypes (Meeting,
;;   Note, Task) for entity notes.
;; - Searches over the note_search database: attribute -> value -> text,
;;   tags, body text, todos, backlinks, live search, recent notes.
;; - Agenda buffer: jump to a todo, mark it done, agenda for the current note.
;; - Link helpers: insert [[links]] to notes, turn note names in the buffer
;;   into links, turn a URL or JIRA key at point into a downloaded note.
;; - Quick capture into today's daily note.
;; - ```exec blocks: run the block's command and show its output inline.
;; - Keeps an `updated:' timestamp in YAML frontmatter on save.
;; - Typing @name in a markdown buffer completes to [[name]].
;; - In insert state, "/" followed quickly by a key inserts a link (/p
;;   project, /e person, /n any note, ...), like the Neovim insert maps.
;;
;; Setup:
;;   (use-package note-search
;;     :load-path "/path/to/note_search/emacs"
;;     :config (note-search-mode 1))

;;; Code:

(require 'cl-lib)
(require 'subr-x)
(require 'consult)

(declare-function markdown-code-block-at-point-p "markdown-mode")
(declare-function evil-insert-state "evil-states")
(declare-function evil-define-key* "evil-core")
(declare-function markdown-mode "markdown-mode")
(defvar evil-state)

;;;; Configuration

(defgroup note-search nil
  "Notes, todos and agenda via the note_search CLI."
  :group 'tools
  :prefix "note-search-")

(defcustom note-search-command "note_search"
  "The note_search executable."
  :type 'string)

(defcustom note-search-notes-directory nil
  "Notes directory.  nil means $NOTE_SEARCH_DIR or ~/.local/share/notes."
  :type '(choice (const :tag "From NOTE_SEARCH_DIR" nil) directory))

(defcustom note-search-templates-directory nil
  "Templates directory.  nil means the templates/ folder in the notes directory."
  :type '(choice (const :tag "Notes directory/templates" nil) directory))

(defcustom note-search-database nil
  "Database file passed with -d.  nil lets note_search use $NOTE_SEARCH_DATABASE."
  :type '(choice (const :tag "CLI default" nil) file))

(defcustom note-search-sources nil
  "Data sources the searches cover, as a list of names.  nil means all
but those with mail.
Change it for the session with `note-search-select-sources'."
  :type '(repeat string))

(defcustom note-search-result-types nil
  "Types (the `type' attribute) the searches show, as a list.  nil means all.
Change it for the session with `note-search-select-types'."
  :type '(repeat string))

(defcustom note-search-find-command "fd"
  "The fd executable used to list note files."
  :type 'string)

(defcustom note-search-date-format "%Y-%m-%d"
  "Date format used for day prefixes in file names."
  :type 'string)

(defcustom note-search-suffix ".md"
  "File name suffix of notes."
  :type 'string)

(defcustom note-search-types
  '(("daily" :dir "daily" :subdir "%Y/%b" :template "daily.md" :day-prefix t)
    ("note" :dir "note" :template "note.md" :ask-for-name t)
    ("person" :dir "person" :template "person.md" :ask-for-name t :has-subtypes t)
    ("project" :dir "project" :template "project.md" :ask-for-name t :has-subtypes t)
    ("company" :dir "company" :template "company.md" :ask-for-name t :has-subtypes t)
    ("department" :dir "department" :template "department.md" :ask-for-name t
     :has-subtypes t))
  "Note types.  Each entry is (NAME . PLIST).
PLIST keys: :dir (folder in the notes directory), :template, :subdir (date
format for a sub folder), :day-prefix (prefix file names with the date),
:ask-for-name (prompt for a title), :has-subtypes (notes for an entity are
created inside the entity's folder, with a subtype)."
  :type '(alist :key-type string :value-type plist))

(defcustom note-search-subtypes
  '(("Meeting" :template "meeting.md" :add-type t :day-prefix t)
    ("Note" :template "note.md" :add-type t :day-prefix t)
    ("Task" :template "task.md" :add-type t :day-prefix t))
  "Subtypes for notes about an entity.  Each entry is (NAME . PLIST).
PLIST keys: :template, :add-type (prefix file name with the subtype),
:day-prefix (prefix file name with the date)."
  :type '(alist :key-type string :value-type plist))

(defcustom note-search-frontmatter-update t
  "When non-nil, keep an `updated:' line in the YAML frontmatter on save."
  :type 'boolean)

(defcustom note-search-frontmatter-format "%Y-%m-%d %H:%M:%S"
  "Time format of the frontmatter `updated:' value."
  :type 'string)

(defcustom note-search-exec-auto-execute nil
  "When non-nil, run exec blocks when a markdown file is opened."
  :type 'boolean)

(defcustom note-search-exec-output-marker "<!-- exec-output -->"
  "Line that marks generated output inside an exec block."
  :type 'string)

(defcustom note-search-insert-trigger "/"
  "Insert-state key that starts a link insertion (e.g. \"/p\").
Read when the package is loaded."
  :type 'string)

(defcustom note-search-insert-timeout 0.6
  "Seconds to wait for the key after `note-search-insert-trigger'."
  :type 'number)

(defcustom note-search-insert-commands
  '((?p . note-search-insert-link-project)
    (?e . note-search-insert-link-person)
    (?c . note-search-insert-link-company)
    (?d . note-search-insert-link-today)
    (?D . note-search-insert-link-department)
    (?t . note-search-insert-link-daily)
    (?f . note-search-insert-file-link)
    (?n . note-search-insert-link)
    (?w . note-search-insert-link-week)
    (?4 . note-search-insert-link-4-weeks)
    (?b . note-search-insert-block))
  "Keys after `note-search-insert-trigger' and the commands they run."
  :type '(alist :key-type character :value-type function))

;;;; Paths and small helpers

(defun note-search-notes-dir ()
  "Return the notes directory, with a trailing slash."
  (file-name-as-directory
   (expand-file-name (or note-search-notes-directory
                         (getenv "NOTE_SEARCH_DIR")
                         "~/.local/share/notes"))))

(defun note-search-templates-dir ()
  "Return the templates directory."
  (expand-file-name (or note-search-templates-directory
                        (expand-file-name "templates" (note-search-notes-dir)))))

(defun note-search--date (format &optional time)
  "Format TIME with FORMAT using English month and day names."
  (let ((system-time-locale "C"))
    (format-time-string format time)))

(defun note-search-machine ()
  "This computer's name for daily notes, or nil.
It is `name' in the [Machine] section of note_search's config file."
  (with-temp-buffer
    (let ((code (condition-case nil
                    (process-file note-search-command nil t nil "machine")
                  (file-missing 0)))
          (out (string-trim (buffer-string))))
      ;; Otherwise the note of another machine would be written to.
      (unless (eq code 0) (user-error "note_search machine: %s" out))
      (unless (string-empty-p out) out))))

(defun note-search--day-name (date)
  "Name, without suffix, of this computer's daily note for DATE."
  (if-let* ((machine (note-search-machine)))
      (concat date "-" machine)
    date))

(defun note-search--type (name)
  "Return the plist of note type NAME."
  (or (cdr (assoc name note-search-types))
      (user-error "Unknown type: %s" name)))

(defun note-search--type-dir (name)
  "Return the folder of note type NAME."
  (expand-file-name (plist-get (note-search--type name) :dir) (note-search-notes-dir)))

(defun note-search--note-name (file)
  "Return FILE's name without directory and markdown extension."
  (replace-regexp-in-string "\\.\\(md\\|markdown\\)\\'" ""
                            (file-name-nondirectory file)))

(defun note-search--markdown-file-p (&optional file)
  "Non-nil if FILE (default: the buffer's file) is a markdown file."
  (when-let* ((f (or file buffer-file-name)))
    (string-match-p "\\.\\(md\\|markdown\\)\\'" f)))

(defun note-search--enter-insert ()
  "Switch to evil insert state when evil is active."
  (when (and (bound-and-true-p evil-local-mode) (fboundp 'evil-insert-state))
    (evil-insert-state)))

(defun note-search--sh-quote (s)
  "Single-quote S for sh, like the Lua plugin does."
  (concat "'" (string-replace "'" "'\\''" s) "'"))

;;;; Running note_search

(defun note-search--base-args ()
  "Global arguments for every note_search call."
  (when note-search-database
    (list "-d" (expand-file-name note-search-database))))

(defun note-search--filtered (args)
  "ARGS plus the source and type filter, if their command is a search.
Everything else, such as completing link names, always sees all notes."
  (append args
          (and note-search-sources
               (member (car args) '("notes" "todos" "segments" "search" "similar"
                                    "values" "attributes"))
               (list "--source" (string-join note-search-sources ",")))
          (and note-search-result-types
               (member (car args) '("notes" "todos" "segments" "search" "similar"))
               (list "--type" (string-join note-search-result-types ",")))))

(defun note-search--filter-label ()
  "The active source and type filter as \" [jira; image, document]\", or \"\"."
  (let ((parts (delq nil (list (and note-search-sources
                                    (string-join note-search-sources ", "))
                               (and note-search-result-types
                                    (string-join note-search-result-types ", "))))))
    (if parts (format " [%s]" (string-join parts "; ")) "")))

(defun note-search--prompt (prompt)
  "PROMPT, which ends in \": \", with the active filter shown in it."
  (concat (string-remove-suffix ": " prompt) (note-search--filter-label) ": "))

(defun note-search--run (&rest args)
  "Run note_search with ARGS.  Return (EXIT-CODE . OUTPUT), stderr merged."
  (with-temp-buffer
    (let* ((default-directory (note-search-notes-dir))
           (code (apply #'process-file note-search-command nil t nil
                        (append (note-search--base-args) args))))
      (cons code (buffer-string)))))

(defconst note-search--empty-result-re
  (concat "\\`No \\(matching \\(notes\\|todos\\|segments\\) found\\."
          "\\|\\(notes\\|attributes\\) found in database\\."
          "\\|values found for field '.*'\\)\\'")
  "Lines note_search prints on stdout when nothing was found.")

(defun note-search--lines (&rest args)
  "Run note_search with ARGS and return stdout lines.
Searches are limited by the source and type filter.  Return nil on
failure or when note_search reports that nothing was found."
  (with-temp-buffer
    (let* ((default-directory (note-search-notes-dir))
           (err (make-temp-file "note-search-err"))
           (code (apply #'process-file note-search-command nil (list t err) nil
                        (append (note-search--base-args) (note-search--filtered args)))))
      (unwind-protect
          (if (eq code 0)
              (seq-remove (lambda (line) (string-match-p note-search--empty-result-re line))
                          (split-string (buffer-string) "[\r\n]+" t))
            (message "note_search failed: %s"
                     (string-trim (with-temp-buffer
                                    (insert-file-contents err)
                                    (buffer-string))))
            nil)
        (delete-file err)))))

(defun note-search--list-values (&rest args)
  "Run note_search with ARGS and return the indented values below the header."
  (let (values)
    (dolist (line (cdr (apply #'note-search--lines args)))
      (when (string-match "\\`[ \t]+\\(.+\\)\\'" line)
        (push (match-string 1 line) values)))
    (nreverse values)))

(defun note-search-tags () "All tags." (note-search--list-values "values" "tag"))
(defun note-search-links () "All links." (note-search--list-values "values" "link"))
(defun note-search-attribute-names () "All attribute names." (note-search--list-values "attributes"))
(defun note-search-attribute-values (attr)
  "All values of attribute ATTR."
  (note-search--list-values "values" (concat "attr:" attr)))

(defun note-search--parse-line (line)
  "Parse a note_search result LINE into (FILE LINE-NUMBER TEXT).
Handles todo lines (\"file\":N text) and note lines (file [N todos, M links])."
  (cond
   ((string-match "\\`\"\\([^\"]+\\)\":\\([0-9]+\\)[ \t]*\\(.*\\)\\'" line)
    (list (match-string 1 line) (string-to-number (match-string 2 line))
          (match-string 3 line)))
   ((or (string-match "\\`\\(.+\\)[ \t]+\\[[0-9]+[ \t]+todos" line)
        (string-match "\\`\\(.+\\)[ \t]+\\[" line))
    (list (match-string 1 line) 1 nil))
   (t (list line 1 nil))))

;;;; Pickers

(defun note-search--candidate (line)
  "Turn a note_search result LINE into a picker candidate."
  (pcase-let* ((`(,file ,lnum ,text) (note-search--parse-line line))
               (rel (file-relative-name file (note-search-notes-dir))))
    (propertize (if text (format "%s:%d  %s" rel lnum text) rel)
                'note-search-loc (cons file lnum))))

(defun note-search--location-state ()
  "Consult state function that previews candidate files at their line."
  (let ((open (consult--temporary-files))
        (preview (consult--jump-preview)))
    (lambda (action cand)
      (unless cand (funcall open))
      (funcall preview action
               (when-let* ((cand)
                           ((eq action 'preview))
                           (loc (get-text-property 0 'note-search-loc cand))
                           ((file-exists-p (car loc))))
                 (consult--marker-from-line-column (funcall open (car loc)) (cdr loc) 0))))))

(defun note-search--find-file (file &optional other-window)
  "Open FILE, in the other window if OTHER-WINDOW is non-nil.
Office files and emails go to the application the system uses for them.  Return
non-nil for a note, nil for a document or image, which has no lines."
  (let ((ext (downcase (or (file-name-extension file) ""))))
    (cond
     ((member ext '("docx" "doc" "xlsx" "xlsm" "xls" "ods" "eml" "emlx" "msg"))
      (call-process (if (eq system-type 'darwin) "open" "xdg-open")
                    nil 0 nil (expand-file-name file))
      nil)
     (t (if other-window (find-file-other-window file) (find-file file))
        (not (member ext '("pdf" "jpg" "jpeg" "png" "tif" "tiff" "heic" "webp")))))))

(defun note-search--visit (loc)
  "Open LOC, a (FILE . LINE) pair."
  (when (note-search--find-file (car loc))
    (goto-char (point-min))
    (forward-line (1- (cdr loc)))))

(defun note-search--pick (prompt lines &optional category candidate)
  "Pick one of the note_search result LINES with PROMPT and open it.
CANDIDATE turns a line into a candidate or nil (default
`note-search--candidate')."
  (let* ((default-directory (note-search-notes-dir))
         (cands (delq nil (mapcar (or candidate #'note-search--candidate) lines)))
         (cand (consult--read cands
                              :prompt prompt
                              :category category
                              :sort nil
                              :require-match t
                              :lookup #'consult--lookup-member
                              :state (note-search--location-state))))
    (when-let* ((loc (and cand (get-text-property 0 'note-search-loc cand))))
      (note-search--visit loc))))

(defun note-search--fd (dir &rest args)
  "List files below DIR (relative names) with fd and ARGS."
  (unless (executable-find note-search-find-command)
    (user-error "%s not found" note-search-find-command))
  (unless (file-directory-p dir)
    (user-error "Directory not found: %s" dir))
  (let ((default-directory (file-name-as-directory dir)))
    (apply #'process-lines-ignore-status note-search-find-command
           "--type" "f" "--color" "never" args)))

(defun note-search-exit-input ()
  "Return the typed text, not the selected candidate (create a new note)."
  (interactive)
  (if (fboundp 'vertico-exit-input) (vertico-exit-input) (exit-minibuffer)))

(defvar-keymap note-search-create-map
  :doc "Minibuffer keys when the typed name may create a new note."
  "M-e" #'note-search-exit-input)

(defun note-search--read-file (prompt dir files &optional require-match)
  "Pick one of FILES (relative to DIR) with PROMPT and file preview.
Without REQUIRE-MATCH, M-e returns the typed text."
  (let* ((default-directory (file-name-as-directory dir))
         (state (consult--file-preview)))
    (consult--read files
                   :prompt prompt
                   :category 'file
                   :require-match require-match
                   :keymap (unless require-match note-search-create-map)
                   :state (lambda (action cand)
                            (funcall state action (and cand (member cand files) cand))))))

;;;; Templates

(defun note-search-render-template (file patterns &optional time)
  "Render template FILE with PATTERNS (plist) at TIME.  nil if FILE is missing."
  (when (file-readable-p file)
    (let* ((time (or time (current-time)))
           (day (* 24 60 60))
           (vars `(("{{date}}" . ,(note-search--date "%A, %B %d, %Y" time))
                   ("{{time}}" . ,(format-time-string "%H:%M:%S" time))
                   ("{{today}}" . ,(note-search--date "%Y-%m-%d" time))
                   ("{{yesterday}}" . ,(note-search--date "%Y-%m-%d" (time-subtract time day)))
                   ("{{tomorrow}}" . ,(note-search--date "%Y-%m-%d" (time-add time day)))
                   ("{{month}}" . ,(note-search--date "%B" time))
                   ("{{year}}" . ,(format-time-string "%Y" time))
                   ("{{title}}" . ,(or (plist-get patterns :title) ""))
                   ("{{name}}" . ,(or (plist-get patterns :name) ""))
                   ("{{type}}" . ,(or (plist-get patterns :type) ""))
                   ("{{ref}}" . ,(or (plist-get patterns :ref) ""))
                   ("{{refname}}" . ,(or (plist-get patterns :refname) ""))))
           (content (with-temp-buffer
                      (insert-file-contents file)
                      (buffer-string))))
      (dolist (var vars content)
        (setq content (string-replace (car var) (cdr var) content))))))

(defun note-search--position-cursor ()
  "Replace the first {{cursor}} with a space and put point there."
  (goto-char (point-min))
  (when (search-forward "{{cursor}}" nil t)
    (replace-match " " t t)
    (backward-char)))

;;;; Note types

(defvar note-search--origin nil
  "Plist (:file :lines :lang) of the buffer a typed note was started from.
Used by `note-search-insert-file-link' and `note-search-insert-block'.")

(defun note-search--save-origin ()
  "Remember the current file and the selected lines (or current line)."
  (let* ((beg (if (use-region-p) (region-beginning) (point)))
         (end (if (use-region-p) (region-end) (point)))
         (text (save-excursion
                 (buffer-substring-no-properties
                  (progn (goto-char beg) (line-beginning-position))
                  (progn (goto-char end) (line-end-position))))))
    (setq note-search--origin
          (list :file (and buffer-file-name (abbreviate-file-name buffer-file-name))
                :lines (split-string text "\n")
                :lang (replace-regexp-in-string
                       "\\(-ts\\)?-mode\\'" "" (symbol-name major-mode))))))

(defun note-search--create (type subtype file patterns)
  "Create FILE of TYPE/SUBTYPE from its template with PATTERNS and open it."
  (if (file-exists-p file)
      (find-file file)
    (let* ((tconf (note-search--type type))
           (stconf (cdr (assoc subtype note-search-subtypes)))
           (tpl (expand-file-name (or (plist-get stconf :template)
                                      (plist-get tconf :template))
                                  (note-search-templates-dir)))
           (content (note-search-render-template
                     tpl (plist-put (copy-sequence patterns) :type type))))
      (unless content (user-error "Template not found: %s" tpl))
      (make-directory (file-name-directory file) t)
      (with-temp-file file (insert content))
      (find-file file)
      (note-search--position-cursor)
      (note-search--enter-insert))))

(defun note-search--open-or-create (type &optional subtype element)
  "Open or create a note of TYPE (and SUBTYPE) for the entity ELEMENT."
  (let* ((tconf (note-search--type type))
         (stconf (cdr (assoc subtype note-search-subtypes)))
         (element (or element ""))
         (title ""))
    (when (plist-get tconf :ask-for-name)
      (setq title (read-string (format "Title of %s note for %s: " (or subtype "") element)))
      (when (string-empty-p title) (user-error "No title given")))
    (let* ((filename (downcase (string-replace " " "_" title)))
           (name filename)
           (refname (string-replace "_" " " element))
           (element (string-replace " " "_" element)))
      (when (or (plist-get stconf :day-prefix) (plist-get tconf :day-prefix))
        (let ((date (note-search--date note-search-date-format)))
          (setq filename (cond ((not (string-empty-p filename)) (concat date "-" filename))
                               ((equal type "daily") (note-search--day-name date))
                               (t date)))
          (when (string-empty-p title) (setq title date))))
      (when (plist-get stconf :add-type)
        (setq filename (concat subtype "-" filename)))
      (let* ((dir (note-search--type-dir type))
             (dir (if (string-empty-p element) dir (expand-file-name element dir)))
             (dir (if-let* ((sub (plist-get tconf :subdir)))
                      (expand-file-name (note-search--date sub) dir)
                    dir))
             (file (expand-file-name (concat filename note-search-suffix) dir)))
        (if (file-exists-p file)
            (find-file file)
          (note-search--create type subtype file
                               (list :title title :name name :ref element
                                     :refname refname)))
        (note-search--mention-same-day)))))

(defun note-search--pick-entity (type)
  "Pick an existing entity of TYPE.  Return its name (lowercase, no suffix)."
  (let* ((dir (note-search--type-dir type))
         (file (note-search--read-file (format "Search for instance of type %s: " type)
                                       dir (note-search--fd dir "--max-depth" "1") t)))
    (downcase (string-remove-suffix note-search-suffix file))))

(defun note-search--create-note (type &optional subtype)
  "Create a note of TYPE; entity types ask for the entity and SUBTYPE first."
  (if (not (plist-get (note-search--type type) :has-subtypes))
      (note-search--open-or-create type)
    (let* ((element (note-search--pick-entity type))
           (subtype (or subtype
                        (completing-read "Choose type: "
                                         (mapcar #'car note-search-subtypes) nil t))))
      (note-search--open-or-create type subtype element))))

;;;###autoload
(defun note-search-note (type &optional subtype)
  "Open or create a note of TYPE (and SUBTYPE).
Interactively, choose the type."
  (interactive (list (completing-read "Choose type: " (mapcar #'car note-search-types) nil t)))
  (note-search--save-origin)
  (note-search--create-note type subtype))

;;;###autoload
(defun note-search-daily () "Open today's daily note." (interactive) (note-search-note "daily"))
;;;###autoload
(defun note-search-person-note () "Create a note for a person." (interactive) (note-search-note "person"))
;;;###autoload
(defun note-search-project-note () "Create a note for a project." (interactive) (note-search-note "project"))
;;;###autoload
(defun note-search-company-note () "Create a note for a company." (interactive) (note-search-note "company"))
;;;###autoload
(defun note-search-department-note () "Create a note for a department." (interactive) (note-search-note "department"))

;;;###autoload
(defun note-search-create-type (type)
  "Open an entity of TYPE, or create it when the typed name does not exist."
  (interactive (list (completing-read "Type: " (mapcar #'car note-search-types) nil t)))
  (let* ((tconf (note-search--type type))
         (dir (note-search--type-dir type))
         (files (note-search--fd dir "--max-depth" "1"))
         (input (note-search--read-file "Search notes (new name: type it, M-e): " dir files)))
    (cond
     ((string-empty-p input))
     ((member input files) (find-file (expand-file-name input dir)))
     ((y-or-n-p (format "Do you want to create %s? " input))
      (let* ((sub (plist-get tconf :subdir))
             (dir (if sub (expand-file-name (note-search--date sub) dir) dir))
             (name (downcase (string-replace " " "_" input)))
             (name (if (plist-get tconf :day-prefix)
                       (concat (note-search--date note-search-date-format) "-" name)
                     name)))
        (note-search--create type nil
                             (expand-file-name (concat name note-search-suffix) dir)
                             (list :title input :name name)))))))

;;;###autoload
(defun note-search-create-project () "Open or create a project." (interactive) (note-search-create-type "project"))
;;;###autoload
(defun note-search-create-person () "Open or create a person." (interactive) (note-search-create-type "person"))
;;;###autoload
(defun note-search-create-company () "Open or create a company." (interactive) (note-search-create-type "company"))
;;;###autoload
(defun note-search-create-department () "Open or create a department." (interactive) (note-search-create-type "department"))

(defun note-search--find-in (dir)
  "Find a file below DIR."
  (consult-fd (file-name-as-directory dir)))

;;;###autoload
(defun note-search-find-note () "Find any note file." (interactive) (note-search--find-in (note-search-notes-dir)))
;;;###autoload
(defun note-search-find-company () "Find a company note." (interactive) (note-search--find-in (note-search--type-dir "company")))
;;;###autoload
(defun note-search-find-project () "Find a project note." (interactive) (note-search--find-in (note-search--type-dir "project")))
;;;###autoload
(defun note-search-find-person () "Find a person note." (interactive) (note-search--find-in (note-search--type-dir "person")))
;;;###autoload
(defun note-search-find-department () "Find a department note." (interactive) (note-search--find-in (note-search--type-dir "department")))
;;;###autoload
(defun note-search-find-daily () "Find a daily note." (interactive) (note-search--find-in (note-search--type-dir "daily")))

;;;###autoload
(defun note-search-day-note (date)
  "Open or create the daily note for DATE (YYYY-MM-DD)."
  (interactive (list (read-string "Enter date (YYYY-MM-DD): " (note-search--date "%Y-%m-%d"))))
  (unless (string-match "\\`\\([0-9]\\{4\\}\\)-\\([0-9]\\{2\\}\\)-\\([0-9]\\{2\\}\\)\\'" date)
    (user-error "Invalid date format.  Use YYYY-MM-DD"))
  (let ((year (string-to-number (match-string 1 date)))
        (month (string-to-number (match-string 2 date)))
        (day (string-to-number (match-string 3 date))))
    (unless (and (<= 1 month 12) (<= 1 day 31))
      (user-error "Invalid date: month/day out of range"))
    (let* ((time (encode-time (list 0 0 12 day month year)))
           (dir (expand-file-name (format "daily/%d/%s" year (note-search--date "%b" time))
                                  (note-search-notes-dir)))
           (file (expand-file-name (concat (note-search--day-name date) ".md") dir)))
      (unless (file-exists-p file)
        (let ((content (or (note-search-render-template
                            (expand-file-name "daily.md" (note-search-templates-dir))
                            (list :title date) time)
                           (format "# %s\n\n---\ncreated: %s\ntype: daily\n---\n\n" date date))))
          (make-directory dir t)
          (with-temp-file file (insert content))
          (message "Created day note: %s" date)))
      (find-file file)
      (note-search--mention-same-day))))

(defun note-search--same-day-files (file)
  "The other daily notes for the day of FILE, written on other machines."
  (when (and file
             (string-match "/daily/\\(?:.*/\\)?\\([0-9]\\{4\\}-[0-9]\\{2\\}-[0-9]\\{2\\}\\)\\(?:-[^/]*\\)?\\.md\\'"
                           file))
    (let ((day (match-string 1 file)))
      (seq-remove (lambda (other)
                    (or (string-search ".sync-conflict-" other)
                        (string= (file-name-nondirectory other) (file-name-nondirectory file))))
                  (and (file-directory-p (file-name-directory file))
                       (directory-files (file-name-directory file) t
                                        (concat "\\`" day "\\(?:-.*\\)?\\.md\\'")))))))

(defun note-search--mention-same-day ()
  "Say so if there are other daily notes for the day of this one."
  (when-let* ((files (note-search--same-day-files buffer-file-name)))
    (message "Also this day: %s (M-x note-search-same-day)"
             (mapconcat #'file-name-base files ", "))))

;;;###autoload
(defun note-search-same-day ()
  "Show another machine's daily note for the day of this one."
  (interactive)
  (let* ((files (or (note-search--same-day-files buffer-file-name)
                    (user-error "There is no other daily note for this day")))
         (names (mapcar #'file-name-nondirectory files))
         (name (if (cdr names) (completing-read "Daily note: " names nil t) (car names))))
    (find-file-other-window (expand-file-name name (file-name-directory buffer-file-name)))))

;;;###autoload
(defun note-search-conflicts ()
  "Compare a file with the copy Syncthing made after a conflict.
Such copies appear when a file was changed on two computers before they
were in step.  Delete the copy when nothing is missing in the file."
  (interactive)
  (let* ((pairs (mapcar (lambda (line) (split-string line "\t"))
                        (or (note-search--lines "conflicts") (user-error "No conflicts"))))
         (copy (if (cdr pairs) (completing-read "Conflict: " (mapcar #'car pairs) nil t) (caar pairs)))
         (original (cadr (assoc copy pairs))))
    (if (file-exists-p original)
        (ediff-files original copy)
      (find-file copy)
      (message "%s is gone, only this copy is left" (file-name-nondirectory original)))))

;;;; Source and type filter

(defun note-search--read-filter (prompt values)
  "Read some of VALUES with PROMPT, comma-separated.  Return nil for all."
  (let* ((values (cons "*all*" values))
         ;; Keep the order, so `*all*' comes first.
         (table (lambda (string pred action)
                  (if (eq action 'metadata)
                      '(metadata (display-sort-function . identity)
                                 (cycle-sort-function . identity))
                    (complete-with-action action values string pred))))
         (chosen (completing-read-multiple prompt table nil t)))
    (unless (member "*all*" chosen)
      (delete-dups (delete "" chosen)))))

(defun note-search--source-names ()
  "Names of all data sources."
  (mapcar (lambda (line) (car (split-string line "\t")))
          (note-search--lines "sources")))

(defun note-search--read-sources ()
  "Ask for data sources.  Return their names, or nil for all."
  (note-search--read-filter
   "Search in sources (comma-separated): "
   (or (note-search--source-names) (user-error "No data sources found"))))

;;;###autoload
(defun note-search-select-sources ()
  "Choose the data sources that searches cover; `*all*' for all of them.
Separate several with commas.  Applies until changed; prompts show it."
  (interactive)
  (setq note-search-sources (note-search--read-sources))
  (message "Searching %s" (if note-search-sources
                              (string-join note-search-sources ", ")
                            "all sources")))

;;;###autoload
(defun note-search-select-types ()
  "Choose the types of notes and documents that searches show; `*all*' for all.
Offers the types found in the selected sources.  Separate several with
commas.  Applies until changed; prompts show it."
  (interactive)
  (let ((types (or (note-search-attribute-values "type")
                   (user-error "No types found in database"))))
    (setq note-search-result-types
          (note-search--read-filter "Show types (comma-separated): " types))
    (message "Showing %s" (if note-search-result-types
                              (string-join note-search-result-types ", ")
                            "all types"))))

(defvar note-search--restart nil
  "Function that opens the current picker again, called with the input.")

(defvar note-search--one-time nil
  "Non-nil while a search uses sources chosen with a prefix argument.
`note-search-sources' is then bound to them just for that search.")

(defun note-search--leave-picker (function &rest args)
  "Close the picker, then call FUNCTION with ARGS.
Sources chosen for one search stay in effect for what FUNCTION opens."
  (let ((one-time note-search--one-time)
        (sources note-search-sources))
    (run-at-time 0 nil (lambda ()
                         (if one-time
                             (let ((note-search--one-time t)
                                   (note-search-sources sources))
                               (apply function args))
                           (apply function args))))
    (abort-recursive-edit)))

(defun note-search--change-filter (select)
  "Leave the picker, run SELECT and open the picker with the same input.
Quitting SELECT keeps the filter."
  (let ((input (minibuffer-contents-no-properties))
        (restart note-search--restart))
    (note-search--leave-picker (lambda ()
                                 (condition-case err
                                     (funcall select)
                                   (quit nil)
                                   (user-error (message "%s" (error-message-string err))))
                                 (funcall restart input)))))

(defun note-search-picker-select-sources ()
  "Change the data sources from within a picker, keeping the input."
  (interactive)
  (note-search--change-filter #'note-search-select-sources))

(defun note-search-picker-select-types ()
  "Change the types from within a picker, keeping the input."
  (interactive)
  (note-search--change-filter #'note-search-select-types))

(defvar-keymap note-search-filter-map
  :doc "Minibuffer keys of the pickers that change the filter."
  "C-c s" #'note-search-picker-select-sources
  "C-c t" #'note-search-picker-select-types)

;;;; Searches

(defvar note-search--last-search nil
  "Plist (:attribute :value :text) of the last interactive search.")

(cl-defun note-search-search-notes (&key tags links attributes text search-body
                                         date-range start-date end-date)
  "Search notes with the given filters and pick one."
  (let* ((args (append (list "notes")
                       (and tags (list "--tags" tags))
                       (and links (list "--links" links))
                       (and attributes (list "--attributes" attributes))
                       (and text (list "--text" text))
                       (and search-body (list "--search-body" search-body))
                       (and date-range (list "--date-range" date-range))
                       (and start-date (list "--start-date" start-date))
                       (and end-date (list "--end-date" end-date))
                       (list "--absolute-path" "--sort" "created")))
         (lines (apply #'note-search--lines args)))
    (if lines
        (note-search--pick (note-search--prompt "Note Search: ") lines 'file)
      (if links
          (message "No notes link to %s%s" links (note-search--filter-label))
        (message "No notes found%s" (note-search--filter-label))))))

(cl-defun note-search-search-todos (&key priority due-date open closed tags text attributes)
  "Search todos with the given filters and pick one."
  (let* ((args (append (list "todos")
                       (and priority (list "--priority" priority))
                       (and due-date (list "--due-date" due-date))
                       (cond (open (list "--open")) (closed (list "--closed")))
                       (and tags (list "--tags" tags))
                       (and text (list "--text" text))
                       (and attributes (list "--attributes" attributes))
                       (list "--absolute-path")))
         (lines (apply #'note-search--lines args)))
    (if lines
        (note-search--pick (note-search--prompt "Todo Search: ") lines)
      (message "No todos found%s" (note-search--filter-label)))))

(defun note-search--read-attribute-value ()
  "Ask for an attribute, then one of its values.  Return (ATTR . VALUE)."
  (let ((attrs (note-search-attribute-names)))
    (unless attrs (user-error "No attributes found in database"))
    (let* ((attr (completing-read "Select Attribute: " attrs nil t))
           (values (or (note-search-attribute-values attr)
                       (user-error "No values found for attribute: %s" attr))))
      (cons attr (completing-read (format "Select Value for %s: " attr) values nil t)))))

(defun note-search--attribute-text-search (todos)
  "Attribute -> value -> optional text; then search notes, or open TODOS."
  (pcase-let* ((`(,attr . ,value) (note-search--read-attribute-value))
               (text (read-string "Search text (optional, RET to skip): ")))
    (setq note-search--last-search (list :attribute attr :value value :text text))
    (let ((attributes (concat attr "=" value))
          (text (and (not (string-empty-p text)) text)))
      (if todos
          (note-search-search-todos :attributes attributes :text text :open t)
        (note-search-search-notes :attributes attributes :text text)))))

;;;###autoload
(defun note-search-interactive-search ()
  "Search notes: pick attribute, then value, then optional text."
  (interactive)
  (note-search--attribute-text-search nil))

;;;###autoload
(defun note-search-interactive-todo ()
  "Search open todos: pick attribute, then value, then optional text."
  (interactive)
  (note-search--attribute-text-search t))

;;;###autoload
(defun note-search-repeat-search ()
  "Repeat the last interactive search."
  (interactive)
  (let ((attr (plist-get note-search--last-search :attribute))
        (value (plist-get note-search--last-search :value))
        (text (plist-get note-search--last-search :text)))
    (unless (and attr value) (user-error "No previous interactive search to repeat"))
    (let ((text (and text (not (string-empty-p text)) text)))
      (message "Repeating search: %s=%s%s" attr value
               (if text (format " (text: %s)" text) ""))
      (note-search-search-notes :attributes (concat attr "=" value) :text text))))

;;;###autoload
(defun note-search-find-by-attributes ()
  "Find a note by attribute values and open it.
Pick an attribute and a value, optionally more pairs (all must match),
then pick one of the matching notes."
  (interactive)
  (let (pairs)
    (while (progn
             (pcase-let ((`(,attr . ,value) (note-search--read-attribute-value)))
               (push (concat attr "=" value) pairs))
             (y-or-n-p (format "Filter: %s.  Add another attribute? "
                               (string-join (reverse pairs) ", ")))))
    (note-search-search-notes :attributes (string-join (nreverse pairs) ","))))

;;;###autoload
(defun note-search-backlink-search ()
  "Pick attribute, value and a matching note; then show notes linking to it."
  (interactive)
  (pcase-let* ((`(,attr . ,value) (note-search--read-attribute-value))
               (filter (concat attr "=" value))
               (lines (or (note-search--lines "notes" "--attributes" filter "--absolute-path")
                          (user-error "No notes found for %s" filter)))
               (default-directory (note-search-notes-dir))
               (cand (consult--read (mapcar #'note-search--candidate lines)
                                    :prompt (format "Select note (%s): " filter)
                                    :category 'file
                                    :sort nil
                                    :require-match t
                                    :lookup #'consult--lookup-member
                                    :state (note-search--location-state)))
               (loc (or (and cand (get-text-property 0 'note-search-loc cand))
                        (user-error "No note selected"))))
    (note-search-search-notes :links (note-search--note-name (car loc)))))

;;;###autoload
(defun note-search-search-by-tag ()
  "Pick a tag and search notes with it."
  (interactive)
  (let ((tags (or (note-search-tags) (user-error "No tags found in database"))))
    (note-search-search-notes :tags (completing-read "Select Tag: " tags nil t))))

;;;###autoload
(defun note-search-search-body (text)
  "Search notes whose body contains TEXT."
  (interactive "sSearch in body: ")
  (note-search-search-notes :search-body text))

;;;###autoload
(defun note-search-live-search (&optional initial)
  "Search note titles, bodies and frontmatter as you type, best match first.
INITIAL is the starting input.  \\<note-search-filter-map>\\[note-search-picker-select-sources] and \\[note-search-picker-select-types] change the sources and types."
  (interactive)
  (let* ((default-directory (note-search-notes-dir))
         (note-search--restart #'note-search-live-search)
         (base (cons note-search-command (note-search--base-args)))
         (cand (consult--read
                (consult--process-collection
                    (lambda (input)
                      (append base (note-search--filtered '("notes" "--absolute-path" "--list"))
                              (unless (string-empty-p input) (list "--text" input))))
                  :min-input 0
                  :transform (consult--async-map #'note-search--candidate))
                :prompt (note-search--prompt "Note Search: ")
                :initial initial
                :keymap note-search-filter-map
                :category 'file
                :sort nil
                :require-match t
                :lookup #'consult--lookup-member
                :state (note-search--location-state))))
    (when-let* ((loc (and cand (get-text-property 0 'note-search-loc cand))))
      (note-search--visit loc))))

;;;; Rows of the result lists

(defvar note-search--headings (make-hash-table :test #'equal)
  "File to (MODIFIED . HEADING), for `note-search--first-heading'.")

(defun note-search--first-heading (file)
  "The first level 1 heading near the start of FILE, or nil.  Cached."
  (when-let* ((modified (file-attribute-modification-time (file-attributes file))))
    (let ((cached (gethash file note-search--headings)))
      (unless (equal (car cached) modified)
        (setq cached (cons modified
                           (with-temp-buffer
                             (insert-file-contents file nil 0 3000)
                             (when (re-search-forward "^# +\\(.*[^ \n]\\)" nil t)
                               (match-string 1)))))
        (puthash file cached note-search--headings))
      (cdr cached))))

(defun note-search--display-title (file &optional title)
  "A readable title for FILE, whose title in the database is TITLE.
Without a title of its own, that is the path.  A JIRA issue then gets the
heading with its summary, other notes their name without `_'."
  (let* ((name (note-search--note-name file))
         (own (and title (not (string-blank-p title))
                   (not (equal (file-name-nondirectory title) name))
                   (string-trim title)))
         (issue (let (case-fold-search) (string-match-p "\\`[A-Z][A-Z0-9]*-[0-9]+\\'" name)))
         (heading (and issue (not own) (ignore-errors (note-search--first-heading file)))))
    (cond
     (issue (let ((text (or own heading)))
              (cond ((null text) name)
                    ((string-prefix-p name text t) text)
                    (t (concat name " " text)))))
     (own)
     ((equal name (file-name-nondirectory file)) name) ; not a note
     (t (string-trim
         (replace-regexp-in-string
          "[- ]?\\([0-9]\\{4\\}-[0-9]\\{2\\}-[0-9]\\{2\\}\\)[- ]?" " \\1 "
          (string-replace "_" " " name)))))))

(defun note-search--folder (file)
  "The folder of FILE to show: relative to the notes, or next to them."
  (let* ((dir (directory-file-name (file-name-directory file)))
         (notes (directory-file-name (note-search-notes-dir)))
         (rel (file-relative-name dir notes)))
    (cond ((equal rel ".") "")
          ((not (string-prefix-p ".." rel)) rel)
          ((string-prefix-p "../.." rel) (abbreviate-file-name dir))
          (t (substring rel 3)))))

(defun note-search--fit (string width &optional tail)
  "STRING cut or padded to WIDTH columns.  With TAIL, keep its end when cutting."
  (if (and tail (> (string-width string) width))
      (concat "…" (truncate-string-to-width string (string-width string)
                                            (- (string-width string) width -1)))
    (truncate-string-to-width string width nil ?\s "…")))

(defun note-search--row-width ()
  "Columns a result row can use."
  (- (window-width (minibuffer-window)) 3))

(defun note-search--row (text file)
  "TEXT, cut if needed, with the folder of FILE at the right edge."
  (let* ((folder (note-search--folder file))
         (folder (if (> (string-width folder) 24) (note-search--fit folder 24 t) folder)))
    (concat (note-search--fit text (- (note-search--row-width) (string-width folder) 2))
            "  " (propertize folder 'face 'shadow))))

(defun note-search--plain (text)
  "Markdown or JIRA TEXT without the markup, on one line."
  (pcase-dolist (`(,re . ,new)
                 '(("%%.*?%%" . "")
                   ("\\[\\[\\(?:[^]|]*|\\)?\\([^]]*\\)]]" . "\\1")
                   ("!?\\[\\([^][]*\\)](\\([^()]*\\))" . "\\1")
                   (" writes on \\([0-9]\\{4\\}-[0-9-]+\\) at [0-9:+]+" . ", \\1")
                   ("{\\(?:noformat\\|code\\|color\\|quote\\|panel\\)[^}]*}" . "")
                   ("\\[~\\([^]]+\\)]" . "@\\1")
                   ("\\*\\*\\|```\\|~~~\\|`" . "")
                   ("\\[\\^\\([^]]+\\)]" . "\\1")
                   ("[ \t]+" . " ")))
    (setq text (replace-regexp-in-string re new text)))
  (string-trim text))

(defun note-search--list-args (input)
  "note_search arguments for `note-search-list' with query INPUT."
  (append '("notes" "--absolute-path" "--sort" "modified"
            "--format" "{updated}\t{title}\t{filename}")
          (unless (string-blank-p input) (list "--query" (string-trim input)))))

(defun note-search--list-candidate (line)
  "Turn a \"UPDATED<TAB>TITLE<TAB>FILE\" LINE into a candidate, or nil."
  (when (string-match "\\`\\([^\t]*\\)\t\\([^\t]*\\)\t\\(.+\\)\\'" line)
    (let ((updated (match-string 1 line))
          (title (match-string 2 line))
          (file (match-string 3 line)))
      (propertize (note-search--row
                   (format "%-16s  %s" updated (note-search--display-title file title)) file)
                  'note-search-loc (cons file 1)))))

(defun note-search--segment-args (input)
  "note_search arguments for `note-search-segments' with query INPUT."
  (append '("segments" "--absolute-path" "--sort" "modified"
            "--format" "{updated}\t{start_line}\t{filename}\t{breadcrumb}\t{text}")
          (unless (string-blank-p input) (list "--query" (string-trim input)))))

(defun note-search--segment-candidate (line)
  "Turn a segment result LINE into a candidate, or nil.
LINE is \"UPDATED<TAB>LINE<TAB>FILE<TAB>BREADCRUMB<TAB>TEXT\"."
  (when (string-match "\\`\\([^\t]*\\)\t\\([0-9]+\\)\t\\([^\t]+\\)\t\\([^\t]*\\)\t" line)
    (note-search--format-segment (format "%-16s" (match-string 1 line)) line)))

(defun note-search--format-segment (prefix line)
  "Candidate for the segment just matched in LINE, shown after PREFIX (or nil).
Match groups 2-4 are the line number, file and breadcrumb; the text
follows the match."
  (let ((lnum (string-to-number (match-string 2 line)))
        (file (match-string 3 line))
        (crumb (match-string 4 line))
        ;; Generated notes can have one huge segment; show only its start.
        (text (string-trim (substring line (match-end 0)
                                      (min (length line) (+ (match-end 0) 200))))))
    (propertize (format "%s%s  %s" (if prefix (concat prefix "  ") "")
                        (propertize (replace-regexp-in-string
                                     (concat (regexp-quote note-search-suffix) "\\( >\\|\\'\\)")
                                     "\\1" crumb)
                                    'face 'shadow)
                        text)
                'note-search-loc (cons file lnum))))

(defun note-search--ranked-args (phrase &optional format)
  "note_search arguments for `note-search-ranked-search' with PHRASE.
FORMAT replaces the output format."
  (list "search" phrase "--absolute-path" "--limit" "30"
        "--format" (or format "{start_line}\t{filename}\t{breadcrumb}\t{text}")))

(defun note-search--ranked-candidate (line)
  "Turn a ranked search result LINE into a candidate, or nil.
LINE is \"SCORE  LINE<TAB>FILE<TAB>BREADCRUMB<TAB>TEXT\"."
  (when (string-match "\\`\\([0-9.]+\\)  \\([0-9]+\\)\t\\([^\t]+\\)\t\\([^\t]*\\)\t" line)
    (note-search--format-segment nil line)))

(defun note-search--unique-transform (candidate)
  "Async step: turn result lines into candidates with CANDIDATE, keep them unique.
Several results can display the same; completion would merge them, so
each candidate gets an invisible running number (consult's tofu)."
  (lambda (sink)
    (let ((n 0))
      (lambda (action)
        (cond
         ((eq action 'flush) (setq n 0) (funcall sink action))
         ((consp action)
          (funcall sink (delq nil (mapcar
                                   (lambda (line)
                                     (when-let* ((cand (funcall candidate line)))
                                       (setq n (1+ n))
                                       (consult--tofu-append cand (% n consult--tofu-range))))
                                   action))))
         (t (funcall sink action)))))))

(defvar note-search--query-tags nil
  "Tags for `note-search-query-capf', fetched once per picker.")

(defvar note-search--query-sources nil
  "Sources that the cached tags and values of `note-search-search' come from.")

(defvar note-search--query-values nil
  "Alist of attribute name to its values, fetched once per picker.")

(defun note-search--live-query (prompt args candidate &optional initial keymap)
  "Read a note_search query live with PROMPT and open the chosen result.
ARGS turns the input into note_search arguments, CANDIDATE a result line
into a candidate.  INITIAL is the starting input, KEYMAP extra minibuffer keys."
  (let* ((default-directory (note-search-notes-dir))
         (base (cons note-search-command (note-search--base-args)))
         ;; The whole input goes to note_search.  The default `perl' style
         ;; would treat a leading `#' or `@' as a separator.
         (consult-async-split-style 'none)
         (note-search--query-tags nil)
         (note-search--query-values nil)
         (cand (minibuffer-with-setup-hook #'note-search--query-minibuffer-setup
                 (consult--read
                  (consult--process-collection
                   (lambda (input) (append base (note-search--filtered (funcall args input))))
                   :min-input 0
                   :transform (note-search--unique-transform candidate))
                  :prompt (note-search--prompt prompt)
                  :initial initial
                  :keymap keymap
                  :category 'note-search-note
                  :sort nil
                  :require-match t
                  :lookup #'consult--lookup-member
                  :state (note-search--location-state)))))
    (when-let* ((loc (and cand (get-text-property 0 'note-search-loc cand))))
      (note-search--visit loc))))

(defvar note-search-list-map)

;;;###autoload
(defun note-search-list (&optional initial)
  "List all notes, newest modified first, and narrow them as you type.
The input is a note_search query: `@name' links to note name, `#tag'
has the tag, a plain word is in the title, body or frontmatter.
All terms must match.  After `@' and `#', `completion-at-point'
offers note names and tags.  \\<note-search-list-map>\\[embark-act] offers note actions,
\\[note-search-list-switch-to-segments] searches segments with the same query,
\\[note-search-picker-select-sources] and \\[note-search-picker-select-types] change the sources and types.  INITIAL is the
starting query."
  (interactive)
  (let ((note-search--restart #'note-search-list))
    (note-search--live-query "Notes (@link #tag word): "
                             #'note-search--list-args #'note-search--list-candidate
                             initial note-search-list-map)))

(defvar note-search-segments-map)

;;;###autoload
(defun note-search-segments (&optional initial)
  "List note segments (heading sections), newest first; narrow as you type.
Same query syntax as `note-search-list'; tags, links and attributes of a
heading also apply to its subsections.  INITIAL is the starting query.
\\<note-search-segments-map>\\[note-search-switch-to-notes] switches to `note-search-open-note' with the same input,
\\[note-search-picker-select-sources] and \\[note-search-picker-select-types] change the sources and types."
  (interactive)
  (let ((note-search--restart #'note-search-segments))
    (note-search--live-query "Segments (@link #tag word): "
                             #'note-search--segment-args #'note-search--segment-candidate
                             initial note-search-segments-map)))

;;;; Note picker

(defun note-search--json-list (json)
  "Parse JSON (array or object text) into lists and alists; nil if blank."
  (unless (string-blank-p json)
    (json-parse-string json :object-type 'alist :array-type 'list
                       :null-object nil :false-object nil)))

(defun note-search--key (value)
  "VALUE as one orderless word: lowercase, no [[ ]] or .md, spaces as `_'."
  (string-replace " " "_" (downcase (replace-regexp-in-string
                                     "\\[\\[\\|]]\\|\"\\|\\.md\\'" ""
                                     (format "%s" value)))))

(defun note-search--note-keys (tags links fields)
  "Search keys \"#tag @link key:value\" from the JSON TAGS, LINKS and FIELDS.
Spaces in a key become `_', so each key is one orderless word."
  (let ((key #'note-search--key) keys)
    (dolist (tag (note-search--json-list tags)) (push (concat "#" (funcall key tag)) keys))
    (dolist (link (note-search--json-list links)) (push (concat "@" (funcall key link)) keys))
    (pcase-dolist (`(,name . ,value) (note-search--json-list fields))
      (unless (memq name '(created updated))
        (dolist (v (if (listp value) value (list value)))
          (when (and v (not (consp v)))
            (push (format "%s:%s" name (funcall key v)) keys)))))
    (string-join (delete-dups (nreverse keys)) " ")))

(defconst note-search--type-width 9 "Width of the type column in the note picker.")

(defun note-search--note-title-width ()
  "Width of the title column in the note picker."
  ;; Next to it: type, folder (24) and date (10), with two spaces between them.
  (min 80 (max 25 (- (note-search--row-width) note-search--type-width 24 10 6))))

(defun note-search--note-candidate (line)
  "Turn LINE into a candidate, or nil.
LINE is \"UPDATED<TAB>FILE<TAB>TITLE<TAB>TAGS<TAB>LINKS<TAB>FIELDS\".
The candidate shows title and type.  The path, the whole title and the search
keys follow invisibly, so that they match."
  (when (string-match "\\`\\([^\t]*\\)\t\\([^\t]+\\)\t\\([^\t]*\\)\t\\([^\t]*\\)\t\\([^\t]*\\)\t\\(.*\\)\\'" line)
    (let* ((updated (match-string 1 line))
           (file (match-string 2 line))
           (title (match-string 3 line))
           (tags (match-string 4 line))
           (links (match-string 5 line))
           (fields (match-string 6 line))
           (keys (or (ignore-errors (note-search--note-keys tags links fields)) ""))
           (type (if (string-match "\\(?:\\`\\| \\)type:\\(\\S-+\\)" keys) (match-string 1 keys) ""))
           (title (note-search--display-title file title)))
      (propertize
       (concat (note-search--fit title (note-search--note-title-width))
               "  " (propertize (note-search--fit type note-search--type-width) 'face 'shadow)
               (propertize (concat "  " (file-relative-name file (note-search-notes-dir))
                                   "  " title "  " keys)
                           'invisible t))
       'note-search-loc (cons file 1)
       'note-search-title title
       'note-search-keys keys
       'note-search-updated (substring updated 0 (min 10 (length updated)))))))

(defun note-search--note-matched-keys (cand input)
  "The search keys of CAND that explain why it matches INPUT.
Words that are visible in the title or folder, and types, need no explanation."
  (let ((visible (concat (get-text-property 0 'note-search-title cand) "\n"
                         (note-search--folder (note-search--note-file cand))))
        (keys (split-string (or (get-text-property 0 'note-search-keys cand) "")))
        (case-fold-search t))
    (string-join
     (delete-dups
      (delq nil (mapcar (lambda (word)
                          (let ((re (regexp-quote word)))
                            (unless (or (string-match-p "\\`\\(?:!\\|type:\\)" word)
                                        (string-match-p re visible))
                              (seq-find (lambda (key) (string-match-p re key)) keys))))
                        (let ((filter (note-search--note-filter input)))
                          (append (split-string (plist-get filter :input))
                                  (apply #'append (plist-get filter :choices)))))))
     " ")))

(defun note-search--note-annotate (cand)
  "The folder and date of note picker candidate CAND, and what matched.
In a narrow window the match takes the place of the folder."
  (let* ((window (active-minibuffer-window))
         (matched (if window
                      (note-search--note-matched-keys
                       cand (with-current-buffer (window-buffer window)
                              (minibuffer-contents-no-properties)))
                    ""))
         (wide (>= (note-search--row-width) 125))
         (folder (note-search--folder (note-search--note-file cand))))
    (concat "  "
            (if (or wide (string-empty-p matched))
                (propertize (note-search--fit folder 24 t) 'face 'shadow)
              (propertize (note-search--fit matched 24) 'face 'consult-highlight-match))
            "  " (propertize (or (get-text-property 0 'note-search-updated cand) "") 'face 'shadow)
            (when (and wide (not (string-empty-p matched)))
              (concat "  " (propertize matched 'face 'consult-highlight-match))))))

(defun note-search--note-file (cand)
  "The absolute file of note picker candidate CAND."
  (car (get-text-property 0 'note-search-loc cand)))

(defun note-search--highlight-regexps (input)
  "Regexps for the words of picker INPUT, to highlight in the preview.
Drops `#', `@' and `key:' prefixes, skips `!' negations; `_' matches a space."
  (delq nil (mapcar (lambda (word)
                      (unless (string-prefix-p "!" word)
                        (let ((w (replace-regexp-in-string "\\`\\(?:[#@]\\|[^:]+:\\)" "" word)))
                          (when (> (length w) 1)
                            (replace-regexp-in-string "_" "[_ ]" (regexp-quote w) t t)))))
                    (split-string input))))

(defun note-search--note-state (&optional search)
  "Consult state function: preview the note with the typed words highlighted.
The preview jumps to the first match.  With SEARCH, for `note-search-search',
it jumps to the candidate's line, and filters in the input are no words."
  (let ((open (consult--temporary-files))
        (preview (consult--jump-preview))
        (overlays nil))
    (lambda (action cand)
      (mapc #'delete-overlay overlays)
      (setq overlays nil)
      (unless cand (funcall open))
      (funcall preview action
               (when-let* ((cand)
                           ((eq action 'preview))
                           (file (note-search--note-file cand))
                           ((file-exists-p file))
                           (buf (funcall open file))
                           (input (with-current-buffer (window-buffer (minibuffer-window))
                                    (minibuffer-contents-no-properties))))
                 (with-current-buffer buf
                   (save-excursion
                     (let ((case-fold-search t) first)
                       (dolist (re (note-search--highlight-regexps
                                    (if search
                                        (plist-get (note-search--parse-search input) :phrase)
                                      (plist-get (note-search--note-filter input) :input))))
                         (goto-char (point-min))
                         ;; Cap per word so a short word in a huge note stays fast.
                         (let ((n 0))
                           (while (and (< n 200) (re-search-forward re nil t))
                             (setq n (1+ n) first (or first (match-beginning 0)))
                             (let ((ov (make-overlay (match-beginning 0) (match-end 0))))
                               (overlay-put ov 'face 'consult-preview-match)
                               (push ov overlays)))))
                       (if search
                           (consult--marker-from-line-column
                            buf (cdr (get-text-property 0 'note-search-loc cand)) 0)
                         (copy-marker (or first (point-min))))))))))))

(defun note-search-note-insert-link (cand)
  "Embark action: insert a [[link]] to note CAND."
  (insert "[[" (downcase (note-search--note-name (note-search--note-file cand))) "]]"))

(defun note-search-note-open-split (cand)
  "Embark action: open note CAND in another window, at its line."
  (when-let* (((note-search--find-file (note-search--note-file cand) t))
              (loc (get-text-property 0 'note-search-loc cand)))
    (goto-char (point-min))
    (forward-line (1- (cdr loc)))))

(defun note-search-note-backlinks (cand)
  "Embark action: search notes linking to note CAND."
  (note-search-search-notes :links (note-search--note-name (note-search--note-file cand))))

(defvar-keymap note-search-note-actions
  :doc "Embark actions on a note in `note-search-open-note'."
  "i" #'note-search-note-insert-link
  "o" #'note-search-note-open-split
  "b" #'note-search-note-backlinks)

(with-eval-after-load 'embark
  (defvar embark-keymap-alist)
  (add-to-list 'embark-keymap-alist '(note-search-note note-search-note-actions)))

(declare-function embark-act "embark")

(defun note-search--segment-query (input)
  "Turn note picker INPUT into a `note-search-segments' query.
`key:value' becomes `[key:value]' and `!word' becomes `-word'."
  (mapconcat (lambda (word)
               (cond ((string-match "\\`!\\(.+\\)" word)
                      (concat "-" (note-search--segment-query (match-string 1 word))))
                     ((string-match "\\`\\([^#@:]+\\):\\(.+\\)" word)
                      (format "[%s:%s]" (match-string 1 word)
                              (string-replace "_" " " (match-string 2 word))))
                     (t word)))
             (split-string input) " "))

(defun note-search-switch-to-segments ()
  "Leave the note picker and search segments with the same input.
Sources from `in:' in the input stay in effect for that search."
  (interactive)
  (let* ((filter (note-search--note-filter (minibuffer-contents-no-properties)))
         (sources (plist-get filter :sources))
         (types (plist-get filter :types))
         (query (string-join
                 (delete "" (cons (note-search--segment-query (plist-get filter :input))
                                  (append (mapcar (lambda (keys)
                                                    (format "(%s)" (mapconcat #'note-search--segment-query
                                                                              keys " OR ")))
                                                  (plist-get filter :choices))
                                          (and (plist-get filter :times)
                                               (list (string-trim (note-search--times-query
                                                                   (plist-get filter :times))))))))
                 " "))
         (note-search-sources (or sources note-search-sources))
         (note-search--one-time (or note-search--one-time (and sources t))))
    (when types
      (setq query (format "%s (%s)" query
                          (mapconcat (lambda (type) (format "[type:%s]" type)) types " OR "))))
    (note-search--leave-picker #'note-search-segments (string-trim query))))

(defun note-search--note-query (query)
  "Turn a `note-search-segments' QUERY into note picker input.
The reverse of `note-search--segment-query'; `[[name]]' becomes `@name'."
  (let ((q query)
        (under (lambda (s) (string-replace " " "_" s))))
    (while (string-match "\\[\\[\\([^]]+\\)]]" q)
      (setq q (replace-match (concat "@" (funcall under (match-string 1 q))) t t q)))
    (while (string-match "\\[\\([^]:]+\\):\\([^]]+\\)]" q)
      (setq q (replace-match (concat (match-string 1 q) ":" (funcall under (match-string 2 q))) t t q)))
    (replace-regexp-in-string "\\(?:^\\|\\s-\\)\\(-\\)\\S-" "!" q t t 1)))

(defun note-search-switch-to-notes ()
  "Leave the segments picker and pick notes with the same input."
  (interactive)
  (let ((input (note-search--note-query (minibuffer-contents-no-properties))))
    (note-search--leave-picker #'note-search-open-note input)))

(defvar-keymap note-search-segments-map
  :doc "Minibuffer keys in `note-search-segments'."
  :parent note-search-filter-map
  "C-o" #'embark-act
  "C-s" #'note-search-switch-to-notes)

(defun note-search-list-switch-to-segments ()
  "Leave `note-search-list' and search segments with the same query."
  (interactive)
  (let ((query (minibuffer-contents-no-properties)))
    (note-search--leave-picker #'note-search-segments query)))

(defvar-keymap note-search-list-map
  :doc "Minibuffer keys in `note-search-list'."
  :parent note-search-filter-map
  "C-o" #'embark-act
  "C-s" #'note-search-list-switch-to-segments)

(defvar-keymap note-search-note-map
  :doc "Minibuffer keys in `note-search-open-note'."
  :parent note-search-filter-map
  "TAB" #'note-search-search-complete
  "C-o" #'embark-act
  "C-c ?" #'note-search-open-note-help
  "C-s" #'note-search-switch-to-segments)

(defconst note-search--file-times '("modified" "created" "updated")
  "Attributes that every note has.")

(defconst note-search--time-regexp
  (concat "\\`\\(?:[<>]=?\\)?\\(?:[0-9]\\{1,5\\}[hdwmy]"
          "\\|[0-9]\\{4\\}\\(?:-[0-9][0-9]\\(?:-[0-9][0-9]\\)?\\|[0-9]\\{4\\}\\)?"
          "\\|today\\|yesterday\\|\\(?:this\\|last\\)_?\\(?:week\\|month\\|year\\)\\)\\'")
  "Matches a time as note_search understands it.")

(defun note-search--attribute-names ()
  "The names of all attributes, cached in `note-search--query-values'."
  (cdr (or (assq 'attributes note-search--query-values)
           (let ((entry (cons 'attributes
                              (delete-dups
                               (append note-search--file-times
                                       (let (note-search-sources)
                                         (ignore-errors (note-search-attribute-names))))))))
             (push entry note-search--query-values)
             entry))))

(defun note-search--attribute (word)
  "Split WORD, `name:value,value', into (NAME . VALUES), or return nil.
Only names that are attributes count, so `std::x' and `http://x' are words."
  (when (string-match "\\`\\([^:\"]+\\):\\([^:/].*\\)?\\'" word)
    (let ((name (match-string 1 word))
          (values (or (match-string 2 word) "")))
      (when-let* ((name (seq-find (lambda (known) (string-equal-ignore-case known name))
                                  (note-search--attribute-names))))
        (cons name (split-string values "," t))))))

(defun note-search--time-filter-p (attribute)
  "Whether ATTRIBUTE, from `note-search--attribute', is about a time.
`jira_created:2026-06' is not: it matches as part of the value."
  (and (cdr attribute)
       (or (member (car attribute) note-search--file-times)
           (seq-every-p (lambda (value)
                          (or (string-match-p "\\`[<>]" value)
                              (and (string-match-p "\\`[a-z]" value)
                                   (string-match-p note-search--time-regexp value))))
                        (cdr attribute)))))

(defun note-search--unquote (word)
  "WORD without quotes around it, which keep it from being a filter."
  (if (string-match "\\`\"\\(.+\\)\"\\'" word) (match-string 1 word) word))

(defun note-search--note-filter (input)
  "Split `note-search-open-note' INPUT into what is matched how.
Return a plist: :input is the text to match against the candidates, :sources
the names after `in:'.  :types is the list of several types of which one must
match, as in `type:a,b'; a single type stays in :input.  :choices has a list
like (\"status:a\" \"status:b\") for each other attribute with several values.
:times are the filters that only note_search can apply, like `modified:<7d'."
  (let (words sources types choices times (pos 0))
    (while (string-match "\\[\\[\\([^]]+\\)]]\\|\\S-+" input pos)
      (setq pos (match-end 0))
      (let ((word (match-string 0 input))
            (link (match-string 1 input)))
        (cond
         (link (push (concat "@" (note-search--key link)) words))
         ((string-match "\\`\\([#@]\\|in:\\|type:\\)\\(.*\\)\\'" word)
          ;; KIND first: `split-string' changes the match data.
          (let* ((kind (downcase (match-string 1 word)))
                 (values (split-string (match-string 2 word) "," t)))
            (cond
             ((equal kind "in:") (setq sources (append sources values)))
             ((and (equal kind "type:") (cdr values))
              (setq types (append types (mapcar #'downcase values))))
             (t (dolist (value values) (push (concat kind (downcase value)) words))))))
         (t
          (let* ((not (if (string-prefix-p "!" word) "!" ""))
                 (attribute (note-search--attribute (string-remove-prefix "!" word)))
                 (keys (mapcar (lambda (value) (concat (car attribute) ":" (downcase value)))
                               (cdr attribute))))
            (cond
             ((note-search--time-filter-p attribute)
              ;; Unfinished ones, as while typing them, are ignored.
              (unless (seq-some (lambda (value) (string-match-p "\\`[<>=]*[0-9]\\{0,3\\}\\'" value))
                                (cdr attribute))
                (push (concat not (string-join keys ",")) times)
                (setcar times (replace-regexp-in-string
                               (concat "," (regexp-quote (car attribute)) ":") "," (car times)))))
             ((null (cddr attribute)) (push (note-search--unquote word) words))
             ;; None of them.
             ((equal not "!") (dolist (key keys) (push (concat "!" key) words)))
             (t (push keys choices))))))))
    (list :input (string-join (nreverse words) " ") :sources sources :types types
          :choices (nreverse choices) :times (nreverse times))))

(defvar note-search--note-cache nil
  "Alist of (SOURCES TIMES . TYPES) to the note candidates, filled once per picker.")

(defvar note-search--note-current nil
  "The candidates of `note-search-open-note' for the sources in its input.")

(defun note-search--times-valid-p (filter)
  "Whether note_search understands all values of FILTER, like `due:<7d'."
  (seq-every-p (lambda (value) (string-match-p note-search--time-regexp value))
               (split-string (replace-regexp-in-string "\\`[^:]+:" "" filter) "," t)))

(defun note-search--times-query (times)
  "The note_search query for TIMES, from `note-search--note-filter'."
  ;; The space keeps a leading "-" from looking like an option.
  (concat " " (mapconcat (lambda (time) (replace-regexp-in-string "\\`!" "-" time)) times " ")))

(defun note-search--note-load (filter)
  "Make the notes of the sources in FILTER the current candidates.
FILTER is from `note-search--note-filter'.  `in:' and `type:' replace the
selected sources and types.  An unknown source has no notes, nor has a
wrong time."
  (let* ((sources (plist-get filter :sources))
         (note-search-sources (or sources note-search-sources))
         (note-search-result-types
          (unless (or (plist-get filter :types)
                      (string-match-p "\\(?:\\`\\| \\)type:" (plist-get filter :input)))
            note-search-result-types))
         (times (plist-get filter :times))
         (key (cons note-search-sources (cons times note-search-result-types))))
    (setq note-search--note-current
          (cdr (or (assoc key note-search--note-cache)
                   (let ((entry
                          (cons key
                                (unless (or (seq-difference
                                             sources (and sources (note-search--sources-table "" nil t)))
                                            (not (seq-every-p #'note-search--times-valid-p times)))
                                  (delq nil (mapcar #'note-search--note-candidate
                                                    (apply
                                                     #'note-search--lines
                                                     "notes" "--absolute-path" "--sort" "modified"
                                                     "--format"
                                                     "{updated}\t{filename}\t{title}\t{tags}\t{links}\t{fields}"
                                                     (and times
                                                          (list "--query" (note-search--times-query times))))))))))
                     (push entry note-search--note-cache)
                     entry))))))

(defun note-search--note-table (string pred action)
  "Completion table of the current candidates of `note-search-open-note'."
  (complete-with-action action note-search--note-current string pred))

(defun note-search--note-style-all (string table pred point)
  "Completion style function of `note-search-open-note'.
Applies the filters in STRING, and leaves the rest to the usual styles.  TABLE,
PRED and POINT are as for `completion-all-completions'."
  (let ((completion-styles (default-value 'completion-styles)))
    (if (not (eq table minibuffer-completion-table))
        ;; Completion of a word in the input.
        (completion-all-completions string table pred point)
      (let* ((filter (note-search--note-filter string))
             (input (plist-get filter :input))
             (types (plist-get filter :types))
             (res (mapcar (lambda (keys) (concat " " (regexp-opt keys)))
                          (append (and types (list (mapcar (lambda (type) (concat "type:" type)) types)))
                                  (plist-get filter :choices)))))
        (note-search--note-load filter)
        (completion-all-completions
         input table
         (if res
             (lambda (cand &rest args)
               (and (let ((case-fold-search t))
                      (seq-every-p (lambda (re) (string-match-p re cand)) res))
                    (or (null pred) (apply pred cand args))))
           pred)
         (length input))))))

(defun note-search--note-style-try (string table pred point)
  "Like `note-search--note-style-all', for `completion-try-completion'."
  (unless (eq table minibuffer-completion-table)
    (let ((completion-styles (default-value 'completion-styles)))
      (completion-try-completion string table pred point))))

(add-to-list 'completion-styles-alist
             '(note-search-note note-search--note-style-try note-search--note-style-all
                                "Filters of `note-search-open-note', then the usual styles."))

(defun note-search--note-capf ()
  "Complete a filter in the `note-search-open-note' input."
  (or (note-search--search-capf) (note-search--note-key-capf)))

(defun note-search--note-minibuffer-setup ()
  "Prepare the minibuffer of `note-search-open-note'."
  (setq-local completion-styles '(note-search-note)
              completion-at-point-functions (list #'note-search--note-capf))
  (add-hook 'minibuffer-exit-hook #'note-search--help-close nil t))

;;;###autoload
(defun note-search-open-note (&optional initial)
  "Pick a note, most recently changed first, and open it.
INITIAL is the starting input.
Each word you type must match (with orderless: in any order) the
path, title or a key: `#tag', `@link', or a frontmatter field like
`type:project'.  `in:source' lists the notes of that source, `modified:<7d'
those changed in the last 7 days.  The preview
highlights the words.  \\<note-search-note-map>\\[note-search-open-note-help] shows the syntax.  \\[embark-act] offers:
insert link, open in other window, show backlinks.
\\[note-search-switch-to-segments] searches heading sections with the same input,
\\[note-search-picker-select-sources] and \\[note-search-picker-select-types] change the sources and types."
  (interactive)
  (let* ((default-directory (note-search-notes-dir))
         (note-search--restart #'note-search-open-note)
         (note-search--query-values nil)
         (note-search--query-tags nil)
         (note-search--query-sources nil)
         (note-search--note-cache nil)
         (note-search--note-current nil)
         (cand (progn
                 (or (note-search--note-load (note-search--note-filter ""))
                     (user-error "No notes in the database%s" (note-search--filter-label)))
                 (minibuffer-with-setup-hook #'note-search--note-minibuffer-setup
                   (consult--read #'note-search--note-table
                                  :prompt (note-search--prompt
                                           (substitute-command-keys
                                            "Note (\\<note-search-note-map>\\[note-search-open-note-help] help): "))
                                  :initial initial
                                  :category 'note-search-note
                                  :annotate (lambda (cand)
                                              (list cand "" (note-search--note-annotate cand)))
                                  :sort nil
                                  :require-match t
                                  :keymap note-search-note-map
                                  :lookup (lambda (selected &rest _)
                                            (car (member selected note-search--note-current)))
                                  :state (note-search--note-state))))))
    (when cand (note-search--find-file (note-search--note-file cand)))))

;;;###autoload
(defun note-search-ranked-search (phrase)
  "Show the heading sections that best match PHRASE, best first.
Ranks by keyword relevance (any of the words counts) and, when
note_search runs with EMBEDDING_MODEL set, by meaning too.  Use it when
you don't remember the exact words.  Interactively, PHRASE is the
active region's text, otherwise it is read from the minibuffer."
  (interactive
   (list (if (use-region-p)
             (prog1 (buffer-substring-no-properties (region-beginning) (region-end))
               (deactivate-mark))
           (read-string "Search (best match): "))))
  (when (string-blank-p phrase)
    (user-error "Nothing to search for"))
  (note-search--pick (note-search--prompt "Best matches: ")
                     (or (apply #'note-search--lines (note-search--ranked-args phrase))
                         (user-error "No matching sections found%s" (note-search--filter-label)))
                     'note-search #'note-search--ranked-candidate))

(defun note-search--snippet (text words width)
  "The part of TEXT that fits in WIDTH columns: its start, or around a match.
WORDS are regexps; the first match of any of them is always included."
  (let* ((case-fold-search t)
         (width (max width 12))
         hit end)
    (dolist (re words)
      (when (and (string-match re text) (or (null hit) (< (match-beginning 0) hit)))
        (setq hit (match-beginning 0) end (match-end 0))))
    (if (or (null hit) (< end width))
        (truncate-string-to-width text width nil nil "…")
      (let* ((start (max 0 (- hit (min 30 (/ width 4)))))
             ;; Start with a whole word.
             (space (string-search " " text start)))
        (when (and space (< space hit)) (setq start (1+ space)))
        (concat "…" (truncate-string-to-width (substring text start) (1- width) nil nil "…"))))))

(defun note-search--search-candidate (line words)
  "Turn a ranked search result LINE into a match, or nil.
That is a plist: :loc, the :title of the note, the :heading path as shown, the
:text, WORDS, the regexps to highlight, and the :similarity in meaning, a string
or nil if unknown.  See `note-search--search-rows'."
  (when (string-match "\\`[0-9.]+  \\([0-9]+\\)\t\\([^\t]+\\)\t\\([^\t]*\\)\t\\([^\t]*\\)\t\\(.*\\)\\'" line)
    (let* ((loc (cons (match-string 2 line) (string-to-number (match-string 1 line))))
           (file (car loc))
           (similarity (match-string 4 line))
           (text (match-string 5 line))
           (crumbs (cdr (split-string (match-string 3 line) " > ")))
           (note (string-match-p "\\.\\(md\\|markdown\\)\\'" file))
           (plain (if note
                      #'note-search--plain
                    (lambda (code) (string-join (split-string code) " "))))
           (heading (when (and note (string-match "\\`#+ +\\(.*?\\)\\(?: / \\|\\'\\)" text))
                      (prog1 (match-string 1 text)
                        (setq text (substring text (match-end 0))))))
           (title (let ((top (or (car crumbs) heading)))
                    ;; A JIRA issue's first heading is its key plus the summary.
                    (if (and top (string-prefix-p (note-search--note-name file) top t))
                        top
                      (note-search--display-title file))))
           ;; A heading that only repeats the title says nothing.
           (new (lambda (name)
                  (not (string-search (downcase (string-replace "_" " " name)) (downcase title)))))
           (crumbs (if (and crumbs (not (funcall new (car crumbs)))) (cdr crumbs) crumbs))
           (heading (and heading (funcall new heading) (funcall plain heading))))
      ;; Newlines arrive as " / ".
      (setq text (funcall plain (replace-regexp-in-string "\\(?: /\\)+ " "  " (concat " " text " "))))
      ;; The heading of a JIRA comment is its author and date.
      (when (and heading (equal (car (last crumbs)) "Comments"))
        (setq crumbs (butlast crumbs)))
      (list :loc loc :title title :text text :words words
            :similarity (and (string-match-p "\\`-?[0-9]" similarity) similarity)
            :heading
            (concat (mapconcat (lambda (crumb)
                                 (propertize (concat (funcall plain crumb) " > ") 'face 'shadow))
                               crumbs)
                    (and heading (concat (propertize heading 'face 'bold) "  ")))))))

(defun note-search--search-row (match first)
  "The row for MATCH, from `note-search--search-candidate'.
The FIRST one of a note has its title and folder, others are indented.
In front is the similarity, if the match has one."
  (let* ((file (car (plist-get match :loc)))
         (words (plist-get match :words))
         (width (note-search--row-width))
         (start (if first
                    (concat (propertize (truncate-string-to-width
                                         (plist-get match :title)
                                         (min 60 (max 25 (/ (* 2 width) 5))) nil nil "…")
                                        'face 'consult-file)
                            "  ")
                  "    "))
         (similarity (plist-get match :similarity))
         (left (concat (and similarity
                            (propertize (format "%5s  " similarity) 'face 'shadow))
                       start (plist-get match :heading)))
         (folder (if first (+ 2 (min 24 (string-width (note-search--folder file)))) 0))
         (text (concat left (note-search--snippet (plist-get match :text) words
                                                  (- width folder (string-width left))))))
    (setq text (consult--highlight-regexps words t text))
    (propertize (if first (note-search--row text file) (note-search--fit text width))
                'note-search-loc (plist-get match :loc))))

(defun note-search--search-rows (matches)
  "Rows for the search MATCHES, those of one note together, at its best match.
Strings, from a list of notes, stay as they are."
  (if (stringp (car matches))
      matches
    ;; Not `seq-group-by': it orders the groups by their last elements.
    (let ((notes (make-hash-table :test #'equal))
          (scored (seq-some (lambda (match) (plist-get match :similarity)) matches))
          files)
      (dolist (match matches)
        ;; Without a similarity, keep the column free.
        (when (and scored (null (plist-get match :similarity)))
          (setq match (plist-put match :similarity "")))
        (let ((file (car (plist-get match :loc))))
          (unless (gethash file notes) (push file files))
          (push match (gethash file notes))))
      (mapcan (lambda (file)
                (cl-loop for match in (nreverse (gethash file notes))
                         for first = t then nil
                         collect (note-search--search-row match first)))
              (nreverse files)))))

(defun note-search--search-transform (candidate)
  "Async step: turn result lines into rows with CANDIDATE, once all have arrived.
Only then is it known which results belong to the same note."
  (lambda (sink)
    (let (lines)
      (lambda (action)
        (cond
         ((eq action 'flush) (setq lines nil))
         ((consp action) (setq lines (append lines action)))
         ((equal action [indicator finished])
          (when lines
            (funcall sink (note-search--search-rows (delq nil (mapcar candidate lines))))
            (setq lines nil))))
        (unless (consp action) (funcall sink action))))))

(defun note-search--parse-search (input)
  "Split `note-search-search' INPUT into its words and filters.
Return a plist: :phrase is a string, :tags, :links, :sources, :types and
:attributes (each `name:value,value') are lists.  A filter without a value,
as while typing it, is ignored."
  (let (words tags links sources types attributes attribute (pos 0))
    (while (string-match "\\[\\[\\([^]]+\\)]]\\|\\S-+" input pos)
      (setq pos (match-end 0))
      (let ((word (match-string 0 input))
            (link (match-string 1 input)))
        (cond
         (link (push link links))
         ((string-match "\\`\\([#@]\\|in:\\|type:\\)\\(.*\\)\\'" word)
          ;; KIND first: `split-string' changes the match data.
          (let* ((kind (downcase (match-string 1 word)))
                 (values (split-string (match-string 2 word) "," t)))
            (pcase kind
              ("#" (setq tags (append tags values)))
              ("@" (setq links (append (reverse values) links)))
              ("in:" (setq sources (append sources values)))
              (_ (setq types (append types values))))))
         ((setq attribute (note-search--attribute word))
          (when (cdr attribute)
            (push (concat (car attribute) ":" (string-join (cdr attribute) ",")) attributes)))
         (t (push (note-search--unquote word) words)))))
    (list :phrase (string-join (nreverse words) " ")
          :tags tags :links (nreverse links) :sources sources :types types
          :attributes (nreverse attributes))))

(defun note-search--search-args (input)
  "note_search arguments for `note-search-search' with INPUT, or nil.
Filters without any words list the matching notes, newest first."
  (let* ((query (note-search--parse-search input))
         (phrase (plist-get query :phrase))
         (tags (plist-get query :tags))
         (links (plist-get query :links))
         (sources (plist-get query :sources))
         (types (plist-get query :types))
         (filter (string-join (plist-get query :attributes) " "))
         (note-search-sources (or sources note-search-sources))
         (note-search-result-types (or types note-search-result-types)))
    (when (or tags links sources types (not (string-empty-p (concat filter phrase))))
      (note-search--filtered
       (cond
        ((not (string-empty-p phrase))
         (append
          ;; The space keeps a leading "-" from looking like an option.
          (note-search--ranked-args
           (concat " " phrase)
           "{start_line}\t{filename}\t{breadcrumb}\t{similarity}\t{text}")
          (unless (string-empty-p filter) (list "--filter" filter))
          (and tags (list "--tags" (string-join tags ",")))
          (and links (list "--links" (string-join links ",")))))
        ((string-empty-p filter)
         (append (note-search--list-args "")
                 (and tags (list "--tags" (string-join tags ",")))
                 (and links (list "--links" (string-join links ",")))))
        ;; A query replaces --tags and --links.
        (t (note-search--list-args
            (string-join (append (list filter)
                                 (mapcar (lambda (tag) (concat "#" tag)) tags)
                                 (mapcar (lambda (link) (format "[[%s]]" link)) links))
                         " "))))))))

(defun note-search--region-words (text)
  "TEXT on one line, without the characters that would make it a filter.
An attribute with a value is put in quotes."
  (mapconcat
   (lambda (word)
     (if (and (not (string-match-p "\\`\\(?:in\\|type\\):" word))
              (cdr (note-search--attribute word)))
         (format "\"%s\"" word)
       word))
   (split-string
    (replace-regexp-in-string
     "\\(\\`\\|\\s-\\)[#@]+" "\\1"
     (replace-regexp-in-string "\\(\\`\\|\\s-\\)\\(in\\|type\\):" "\\1\\2: "
                               (replace-regexp-in-string "\\[\\[\\|]]" "" text))))
   " "))

(defconst note-search--help-buffer "*note-search-help*")

(defun note-search--help-close ()
  "Close the help of a search.  Return non-nil if it was open."
  (when-let* ((buffer (get-buffer note-search--help-buffer)))
    (when-let* ((window (get-buffer-window buffer)))
      (quit-window nil window))
    (kill-buffer buffer)))

(defun note-search--help-toggle (text)
  "Show TEXT as help next to the search, or hide it.
The first %s in TEXT becomes the list of sources, the second that of types."
  (unless (note-search--help-close)
    (let ((sources (note-search--source-names))
          (types (let (note-search-sources) (note-search-attribute-values "type"))))
      (with-current-buffer (get-buffer-create note-search--help-buffer)
        (insert (format (substitute-command-keys text)
                        (string-join sources ", ") (string-join types ", ")))
        (goto-char (point-min))
        (while (re-search-forward "^[A-Z][A-Z ]+\\b" nil t)
          (put-text-property (match-beginning 0) (match-end 0) 'face 'bold))
        (goto-char (point-min))
        (setq-local cursor-type nil word-wrap t truncate-lines nil)
        (setq buffer-read-only t)
        (display-buffer (current-buffer)
                        '(display-buffer-in-side-window (side . right) (window-width . 54)))))))

(defun note-search-search-help ()
  "Show or hide the search syntax of `note-search-search'.
It also disappears when the search ends."
  (interactive)
  (note-search--help-toggle "\\<note-search-search-map>\
SEARCH
  ssh key          best matches first; any word
                   counts, and so does the meaning

FILTERS  (anywhere in the input, all must match)
  #tag             has the tag
  @note            links to the note
  @my_note         _ also stands for a space
  in:jira          only this source
  type:meeting     only this type
  status:done      any other attribute
  in:notes,jira    one of several, for all of these
  modified:<7d     changed in the last 7 days
  \"status:done\"    in quotes: just text

TIMES  (for modified:, created: and other dates)
  <7d  >1y         not older, older; h d w m y
  2026-12          a day, month or year; also with
                   < <= > >=
  last_week        today, yesterday, this_month...

  Without words, filters list the matching
  notes, newest first.  in: and type: replace the
  selected sources and types for this search.

SOURCES
  %s

TYPES
  %s

KEYS
  \\[note-search-search-complete]  complete the value of a filter;
         after : the name of an attribute
  \\[note-search-picker-select-sources]  change the sources
  \\[note-search-picker-select-types]  change the types
  \\[embark-act]  actions: insert link, open in other
         window, backlinks
  \\[note-search-search-help]  hide this help

EXAMPLES
  ssh key in:jira
  budget type:meeting #project
  login status:open,backlog modified:<1m
  @harald in:notes
"))

(defun note-search-open-note-help ()
  "Show or hide the search syntax of `note-search-open-note'.
It also disappears when the picker closes."
  (interactive)
  (note-search--help-toggle "\\<note-search-note-map>\
OPEN NOTE
  tse weekly       notes with all these words in the
                   path, title, tags or fields;
                   part of a word is enough

FILTERS  (all must match; part of a name is enough)
  #tag             has the tag
  @note            links to the note
  @my_note         _ also stands for a space
  in:jira          only this source (full name)
  type:meeting     only this type
  people:harald    any other frontmatter field
  in:notes,jira    one of several, for all of these
  modified:<7d     changed in the last 7 days
  !draft  !#tag    does not match

TIMES  (for modified:, created: and other dates)
  <7d  >1y         not older, older; h d w m y
  2026-12          a day, month or year; also with
                   < <= > >=
  last_week        today, yesterday, this_month...

  in: and type: replace the selected sources and
  types while they are in the input.

SOURCES
  %s

TYPES
  %s

KEYS
  \\[note-search-search-complete]  complete the value of a filter;
         after : the name of an attribute
  \\[note-search-switch-to-segments]  search sections with the same input
  \\[note-search-picker-select-sources]  change the sources
  \\[note-search-picker-select-types]  change the types
  \\[embark-act]  actions: insert link, open in other
         window, backlinks
  \\[note-search-open-note-help]  hide this help

EXAMPLES
  weekly type:meeting
  login in:jira type:bug modified:<1m
  @alex_k #project
"))

(defvar-keymap note-search-search-map
  :doc "Minibuffer keys in `note-search-search'."
  :parent note-search-filter-map
  "TAB" #'note-search-search-complete
  "C-o" #'embark-act
  "C-c ?" #'note-search-search-help)

(defun note-search--search-minibuffer-setup ()
  "Prepare the minibuffer of `note-search-search'."
  (setq-local completion-at-point-functions (list #'note-search--search-capf))
  (add-hook 'minibuffer-exit-hook #'note-search--help-close nil t))

;;;###autoload
(defun note-search-search (&optional initial)
  "Search all heading sections as you type, best match first.
Further matches of a note are indented below its first one.
Ranks like `note-search-ranked-search': any of the words counts, and with
EMBEDDING_MODEL set the meaning too.  `#tag', `@note', `in:source' and
`type:type' limit the results, and so do `modified:<7d' and any other
`attribute:value'; without other words they list notes.
INITIAL is the starting input; interactively the active region's text,
which you can still edit.
\\<note-search-search-map>\\[note-search-search-help] shows the search syntax,
\\[embark-act] offers note actions,
\\[note-search-picker-select-sources] and \\[note-search-picker-select-types] change the sources and types."
  (interactive
   (list (when (use-region-p)
           (prog1 (note-search--region-words (buffer-substring-no-properties
                                              (region-beginning) (region-end)))
             (deactivate-mark)))))
  (let* ((default-directory (note-search-notes-dir))
         (note-search--restart #'note-search-search)
         (base (cons note-search-command (note-search--base-args)))
         ;; Without this, a leading `#' would be taken as a separator.
         (consult-async-split-style 'none)
         (note-search--query-tags nil)
         (note-search--query-values nil)
         (note-search--query-sources nil)
         (words nil)
         (cand (minibuffer-with-setup-hook #'note-search--search-minibuffer-setup
                 (consult--read
                  (consult--process-collection
                      (lambda (input)
                        (when-let* ((args (note-search--search-args input)))
                          (setq words (note-search--highlight-regexps
                                       (plist-get (note-search--parse-search input) :phrase)))
                          (append base args)))
                    :min-input 2
                    :transform (consult--async-pipeline
                                (note-search--search-transform
                                 (lambda (line)
                                   (or (note-search--search-candidate line words)
                                       (note-search--list-candidate line))))
                                (note-search--unique-transform #'identity)))
                  :prompt (note-search--prompt
                           (substitute-command-keys
                            "Search (\\<note-search-search-map>\\[note-search-search-help] help): "))
                  :initial initial
                  :keymap note-search-search-map
                  :category 'note-search-note
                  :sort nil
                  :require-match t
                  :lookup #'consult--lookup-member
                  :state (note-search--note-state t)))))
    (when-let* ((loc (and cand (get-text-property 0 'note-search-loc cand))))
      (note-search--visit loc))))

(defvar note-search--backlinks-start)

;; Ollama only reads the start of longer texts anyway.
(defconst note-search--similar-max-chars 20000
  "How much of a note `note-search-similar' compares.")

(defun note-search--similar-text (section)
  "Text of the note in this buffer, without frontmatter and backlinks.
With SECTION non-nil, only from the heading above point to the next one."
  (save-excursion
    (save-restriction
      (widen)
      (let ((pos (point))
            (beg (progn (goto-char (point-min))
                        (if (and (looking-at "---$")
                                 (re-search-forward "^---$" nil t 2))
                            (line-beginning-position 2)
                          (point-min))))
            (end (or note-search--backlinks-start (point-max))))
        (when section
          (let (fence)
            (goto-char beg)
            (while (< (point) end)
              (cond ((looking-at "[ \t]*\\(```\\|~~~\\)") (setq fence (not fence)))
                    ((or fence (not (looking-at "#+ "))))
                    ((<= (point) pos) (setq beg (point)))
                    (t (setq end (point))))
              (forward-line 1))))
        (string-trim (buffer-substring-no-properties
                      beg (min end (+ beg note-search--similar-max-chars))))))))

(defun note-search--similar-lines (lines file)
  "Keep the first (best) of the result LINES for each note, none for FILE."
  (let ((own (file-truename file)) seen)
    (seq-filter (lambda (line)
                  (when (string-match "\\`[0-9.]+  [0-9]+\t\\([^\t]+\\)\t" line)
                    (let ((other (match-string 1 line)))
                      (unless (member other seen)
                        (push other seen)
                        (not (equal (file-truename other) own))))))
                lines)))

(defun note-search--similar-candidate (line)
  "Like `note-search--ranked-candidate' for LINE, but shows the score."
  (when (string-match "\\`\\([0-9.]+\\)  \\([0-9]+\\)\t\\([^\t]+\\)\t\\([^\t]*\\)\t" line)
    (note-search--format-segment (substring (match-string 1 line) 0 4) line)))

;;;###autoload
(defun note-search-similar (&optional section)
  "Show the notes closest in meaning to the current note, best first.
With SECTION, compare only the heading section at point, like
`note-search-similar-section'.  Each note is listed once, at its best
matching section.  Needs EMBEDDING_MODEL, like `note_search similar'."
  (interactive)
  (unless (note-search--markdown-file-p) (user-error "Not a markdown note"))
  (let ((text (note-search--similar-text section)))
    (when (string-empty-p text) (user-error "Nothing to compare"))
    (note-search--pick
     (note-search--prompt (if section "Similar to section: " "Similar notes: "))
     (or (seq-take (note-search--similar-lines
                    ;; Many of the results can be sections of the same note.
                    ;; The space keeps a leading "-" from looking like an option.
                    (note-search--lines "similar" (concat " " text)
                                        "--absolute-path" "--limit" "200"
                                        "--format" "{start_line}\t{filename}\t{breadcrumb}\t{text}")
                    buffer-file-name)
                   30)
         (user-error "No similar notes found%s" (note-search--filter-label)))
     'note-search #'note-search--similar-candidate)))

;;;###autoload
(defun note-search-similar-section ()
  "Show the notes closest in meaning to the heading section at point."
  (interactive)
  (note-search-similar t))

(defun note-search--wiki-link-at-point ()
  "Return the name inside the [[...]] link at point, or nil."
  (let ((pos (point)) (bol (line-beginning-position)) found)
    (save-excursion
      (goto-char bol)
      (while (and (not found) (re-search-forward "\\[\\[\\(.*?\\)\\]\\]" (line-end-position) t))
        (when (and (>= pos (match-beginning 0)) (< pos (match-end 0)))
          (setq found (match-string-no-properties 1)))))
    found))

;;;###autoload
(defun note-search-search-backlinks ()
  "Search notes linking to the [[link]] (or word) at point."
  (interactive)
  (let ((name (or (note-search--wiki-link-at-point)
                  (let ((before (buffer-substring-no-properties
                                 (line-beginning-position)
                                 (min (1+ (point)) (line-end-position)))))
                    (and (string-match "\\([^ \t]+\\)\\'" before) (match-string 1 before))))))
    (when (or (null name) (string-empty-p name))
      (user-error "No link found under cursor"))
    (note-search-search-notes :links (string-remove-suffix ".md" name))))

;;;###autoload
(defun note-search-references ()
  "Search notes linking to the current note."
  (interactive)
  (unless buffer-file-name (user-error "Buffer is not visiting a file"))
  (note-search-search-notes :links (note-search--note-name buffer-file-name)))

;;;###autoload
(defun note-search-search-today () "Notes created today." (interactive)
       (note-search-search-notes :date-range "today"))
;;;###autoload
(defun note-search-search-this-week () "Notes created this week." (interactive)
       (note-search-search-notes :date-range "this_week"))
;;;###autoload
(defun note-search-search-last-4-weeks ()
  "Notes created in the last 4 weeks."
  (interactive)
  (note-search-search-notes
   :start-date (format-time-string "%Y%m%d" (time-subtract nil (* 28 24 60 60)))
   :end-date (format-time-string "%Y%m%d")))

;;;###autoload
(defun note-search-search-recent ()
  "Pick a range (today, this week, last 4 weeks) and search notes."
  (interactive)
  (pcase (completing-read "Recent Notes: " '("Today" "This Week" "Last 4 Weeks") nil t)
    ("Today" (note-search-search-today))
    ("This Week" (note-search-search-this-week))
    ("Last 4 Weeks" (note-search-search-last-4-weeks))))

(defvar note-search--chosen-sources nil
  "List of the sources just chosen with a prefix argument, or nil.
Passes them from the interactive part of `note-search--ask-sources' to
its body.")

(defun note-search--ask-sources (command &rest args)
  "Call the search COMMAND with ARGS.
With any prefix argument, such as \\[universal-argument] or a number typed before
the key in evil, first ask for the data sources to search, just this once."
  (interactive
   (lambda (spec)
     (setq note-search--chosen-sources nil)
     (if (not current-prefix-arg)
         (advice-eval-interactive-spec spec)
       ;; Before the command asks its own questions: they offer, for
       ;; example, only the tags of these sources.
       (let* ((note-search-sources (note-search--read-sources))
              (note-search--one-time t)
              (current-prefix-arg nil)
              (args (advice-eval-interactive-spec spec)))
         (setq note-search--chosen-sources (list note-search-sources))
         args))))
  (if note-search--chosen-sources
      (let ((note-search-sources (car note-search--chosen-sources))
            (note-search--one-time t)
            (current-prefix-arg nil))
        (setq note-search--chosen-sources nil)
        (apply command args))
    (apply command args)))

;; Advice, as each command's own `interactive' form has to run with the
;; chosen sources too.
(dolist (command '(note-search-interactive-search note-search-interactive-todo
                   note-search-repeat-search note-search-find-by-attributes
                   note-search-backlink-search note-search-search-by-tag
                   note-search-search-body note-search-live-search
                   note-search-list note-search-segments note-search-open-note
                   note-search-search note-search-ranked-search note-search-similar
                   note-search-similar-section
                   note-search-search-backlinks note-search-references
                   note-search-search-today note-search-search-this-week
                   note-search-search-last-4-weeks note-search-search-recent))
  (advice-add command :around #'note-search--ask-sources))

;;;###autoload
(defun note-search-search-files ()
  "Find a file in the notes directory."
  (interactive)
  (note-search-find-note))

;;;; Replace note names with links

(defun note-search--note-names ()
  "Return all note names from the database."
  (delete-dups
   (mapcar (lambda (line) (string-trim line)) (note-search--lines "list-names"))))

(defun note-search--name-regexp (name)
  "Regexp matching NAME with _, - and space interchangeable."
  (mapconcat (lambda (c) (if (memq c '(?_ ?- ?\s)) "[-_ ]" (regexp-quote (string c))))
             name ""))

(defun note-search--inside-link-p (pos)
  "Non-nil if POS is inside a [[...]] link on its line."
  (save-excursion
    (goto-char pos)
    (let ((open (save-excursion (search-backward "[[" (line-beginning-position) t)))
          (close (save-excursion (search-backward "]]" (line-beginning-position) t))))
      (and open (or (null close) (> open close))))))

;;;###autoload
(defun note-search-replace-links ()
  "Turn mentions of note names in the buffer into [[links]].
Longest names first; `_', `-' and space match each other; case is ignored."
  (interactive)
  (let ((names (or (note-search--note-names) (user-error "No notes found in database")))
        (case-fold-search t)
        (count 0))
    (setq names (sort names (lambda (a b) (> (length a) (length b)))))
    (save-excursion
      (dolist (name names)
        (unless (string-empty-p name)
          (let ((re (note-search--name-regexp name))
                (link (concat "[[" (downcase name) "]]")))
            (goto-char (point-min))
            (while (re-search-forward re nil t)
              (let ((beg (match-beginning 0)) (end (match-end 0)))
                (if (or (and (char-before beg)
                             (string-match-p "[[:alnum:]_-]" (string (char-before beg))))
                        (and (char-after end)
                             (string-match-p "[[:alnum:]_-]" (string (char-after end))))
                        (note-search--inside-link-p beg))
                    (goto-char (1+ beg))
                  (delete-region beg end)
                  (goto-char beg)
                  (insert link)
                  (cl-incf count))))))))
    (message "Replaced %d mention%s with links" count (if (= count 1) "" "s"))))

;;;; Agenda

(defconst note-search--agenda-link-re
  "\\[\\([^]]+\\)\\][ \t]*([ \t]*<\\(.+?\\):\\([0-9]+\\)[ \t]*>)"
  "Agenda todo link: [Name](</path/file.md:LINE >).")

(defun note-search--agenda-location ()
  "Return (FILE . LINE) of the agenda todo link on the current line."
  (let ((line (buffer-substring-no-properties (line-beginning-position) (line-end-position))))
    (unless (string-match note-search--agenda-link-re line)
      (user-error "No file link found on this line"))
    (let ((file (string-trim (match-string 2 line)))
          (lnum (string-to-number (match-string 3 line))))
      (unless (file-exists-p file) (user-error "File not found: %s" file))
      (cons file lnum))))

(defun note-search--show-agenda (buffer-name args)
  "Run note_search agenda with ARGS and show the output in BUFFER-NAME."
  (pcase-let ((`(,_code . ,output) (apply #'note-search--run "agenda" args)))
    (when (string-empty-p (string-trim output))
      (user-error "No agenda content generated"))
    (with-current-buffer (get-buffer-create buffer-name)
      (let ((inhibit-read-only t))
        (erase-buffer)
        (insert output))
      (when (fboundp 'markdown-mode) (markdown-mode))
      (goto-char (point-min))
      (set-buffer-modified-p nil))
    (switch-to-buffer buffer-name)))

;;;###autoload
(defun note-search-agenda (&optional no-summary)
  "Show the agenda in a buffer.  With prefix arg NO-SUMMARY, hide the summary."
  (interactive "P")
  (let ((date (note-search--date "%Y-%m-%d")))
    (note-search--show-agenda (format "Agenda-%s.md" date)
                              (and no-summary '("--no-summary")))
    (message "Agenda generated for %s" date)))

;;;###autoload
(defun note-search-agenda-current (&optional no-summary)
  "Show the agenda for the current note.  Prefix arg NO-SUMMARY hides the summary."
  (interactive "P")
  (unless buffer-file-name (user-error "No file associated with current buffer"))
  (let* ((name (note-search--note-name buffer-file-name))
         (type (save-excursion
                 (goto-char (point-min))
                 (when (looking-at "---\n")
                   (let ((end (save-excursion (re-search-forward "^---$" nil t 2))))
                     (when (and end (re-search-forward "^type:[ \t]*#?\\([^ \t\n]+\\)" end t))
                       (match-string-no-properties 1))))))
         (flag (pcase type ("company" "-C") ("person" "-E") ("department" "-D"))))
    (note-search--show-agenda (format "Agenda-%s-%s.md" name (note-search--date "%Y-%m-%d"))
                              (append (and flag (list flag))
                                      (and no-summary '("--no-summary"))
                                      (list name)))
    (message "Agenda generated for %s (type: %s)" name (or type "project"))))

;;;###autoload
(defun note-search-agenda-jump ()
  "Open the file and line of the agenda todo on the current line."
  (interactive)
  (let ((loc (note-search--agenda-location)))
    (note-search--visit loc)
    (recenter)
    (message "Jumped to %s:%d" (car loc) (cdr loc))))

(defun note-search--mark-done (line date)
  "Return todo LINE marked done on DATE."
  (let ((line (replace-regexp-in-string "\\`- \\[[ \t]*\\]" "- [x]" line t t)))
    (if (string-match-p "[ \t]+✅" line)
        line
      (format "%s ✅ [[%s]]" line date))))

;;;###autoload
(defun note-search-agenda-done ()
  "Mark the agenda todo on the current line as done in its note."
  (interactive)
  (pcase-let* ((`(,file . ,lnum) (note-search--agenda-location))
               (date (note-search--date "%Y-%m-%d"))
               (existing (find-buffer-visiting file))
               (buf (or existing (find-file-noselect file))))
    (unwind-protect
        (with-current-buffer buf
          (save-excursion
            (goto-char (point-min))
            (unless (zerop (forward-line (1- lnum)))
              (user-error "Line number out of range"))
            (let ((line (buffer-substring-no-properties (line-beginning-position)
                                                        (line-end-position))))
              (unless (string-match-p "\\`- \\[ \\]" line)
                (user-error "This line is not an open todo item"))
              (delete-region (line-beginning-position) (line-end-position))
              (insert (note-search--mark-done line date))))
          (save-buffer))
      (unless existing (kill-buffer buf)))
    (let ((inhibit-read-only t)
          (line (buffer-substring-no-properties (line-beginning-position) (line-end-position))))
      (save-excursion
        (delete-region (line-beginning-position) (line-end-position))
        (goto-char (line-beginning-position))
        (insert (note-search--mark-done line date))))
    (message "Marked as done: %s:%d" file lnum)))

;;;; Quick capture

(defvar-keymap note-search-capture-mode-map
  :doc "Keymap for the quick capture buffer."
  "C-c C-c" #'save-buffer
  "C-c C-k" #'note-search-capture-discard)

(define-minor-mode note-search-capture-mode
  "Quick capture buffer.  Save (C-s, :w, C-c C-c) sends it to today's daily note."
  :lighter " Capture")

(defun note-search--close-buffer (buf)
  "Kill BUF and close its window (soon, outside the current command)."
  (run-at-time 0 nil
               (lambda ()
                 (when (buffer-live-p buf)
                   (let ((win (get-buffer-window buf)))
                     (with-current-buffer buf (set-buffer-modified-p nil))
                     (kill-buffer buf)
                     (when (and (window-live-p win) (not (one-window-p)))
                       (delete-window win)))))))

(defun note-search-capture-discard ()
  "Close the capture buffer without saving."
  (interactive)
  (note-search--close-buffer (current-buffer)))

(defvar-local note-search--capture-context nil
  "Line recording when and where the capture was started.")

(defvar-local note-search--capture-title nil
  "Heading of a `note-search-daily-subnote' buffer, or nil.")

(defun note-search--subnote-body (title content time)
  "Daily sub-note text for TITLE and CONTENT, written at TIME.
The same block smarthistory's create-note dialog writes: a level-3
heading of TITLE plus every [[link]] and #tag of TITLE and CONTENT it
doesn't already contain, a [time:: HH:MM] line, then CONTENT."
  (let* ((title (string-trim title))
         (content (string-trim content))
         (combined (concat title "\n" content))
         (heading title)
         (pos 0) links tags)
    (while (string-match "\\[\\[\\(.*?\\)\\]\\]" combined pos)
      (cl-pushnew (match-string 0 combined) links :test #'equal)
      (setq pos (match-end 0)))
    (setq pos 0)
    (while (string-match "\\(?:\\`\\|[^[:alnum:]_]\\)#\\([[:alnum:]_-]+\\)" combined pos)
      (cl-pushnew (match-string 1 combined) tags :test #'equal)
      (setq pos (match-end 1)))
    (dolist (link (nreverse links))
      (unless (string-search link heading)
        (setq heading (string-trim-left (concat heading " " link)))))
    (dolist (tag (nreverse tags))
      (unless (string-search tag heading)
        (setq heading (string-trim-left (concat heading " #" tag)))))
    (format "### %s\n[time:: %s]\n%s" heading (format-time-string "%H:%M" time) content)))

(defun note-search--capture-context-line (time &optional file line)
  "\"Created: TIME\", plus a link to FILE at LINE when FILE is non-nil.
A note in the notes directory gets a [[link]], any other file a path link."
  (concat "Created: " (format-time-string "%Y-%m-%d %H:%M" time)
          (when file
            (concat " from "
                    (if (and (note-search--markdown-file-p file)
                             (file-in-directory-p file (note-search-notes-dir)))
                        (format "[[%s]]" (downcase (note-search--note-name file)))
                      (format "[%s:%d](<%s>)" (file-name-nondirectory file) line file))))))

(defun note-search--capture-submit ()
  "Send the capture buffer to `note_search create-note -t daily'."
  (let ((text (string-trim-right (buffer-string))))
    (if (and (string-match-p "\\`[ \t\n]*\\(###[ \t\n]*\\)?\\'" text)
             (string-blank-p (or note-search--capture-title "")))
        (message "Discarded empty note")
      (when note-search--capture-title
        (setq text (note-search--subnote-body note-search--capture-title text nil)))
      ;; The context goes right below the first line (the ### heading).
      (when note-search--capture-context
        (setq text (if (string-match "\n" text)
                       (concat (substring text 0 (match-beginning 0)) "\n"
                               note-search--capture-context (substring text (match-beginning 0)))
                     (concat text "\n" note-search--capture-context))))
      (make-process
       :name "note-search-capture"
       :command (list note-search-command "create-note" "-t" "daily" text)
       :buffer (generate-new-buffer " *note-search-capture-output*")
       :sentinel (lambda (proc _event)
                   (unless (process-live-p proc)
                     (let ((out (with-current-buffer (process-buffer proc) (buffer-string))))
                       (if (zerop (process-exit-status proc))
                           (message "Note captured")
                         (message "create-note failed: %s" (string-trim out)))
                       (kill-buffer (process-buffer proc)))))))
    (note-search--close-buffer (current-buffer))
    t))

;;;###autoload
(defun note-search-quick-capture ()
  "Open a capture buffer; saving it appends the text to today's daily note.
The note records the time and links the file you started from, if any."
  (interactive)
  (let ((buf (generate-new-buffer "note-search-quick-capture"))
        (context (note-search--capture-context-line
                  nil buffer-file-name (line-number-at-pos))))
    (with-current-buffer buf
      (when (fboundp 'markdown-mode) (markdown-mode))
      (insert "### ")
      ;; A file name lets every save command (C-s, :w, C-x C-s) work; the
      ;; write hook sends the text instead of writing the file.
      (setq buffer-file-name (expand-file-name "note-search-quick-capture.md"
                                               temporary-file-directory))
      (add-hook 'write-contents-functions #'note-search--capture-submit nil t)
      (note-search-capture-mode 1)
      (setq note-search--capture-context context)
      (set-buffer-modified-p nil))
    (pop-to-buffer buf '(display-buffer-below-selected))
    (goto-char (point-max))
    (note-search--enter-insert)))

;;;###autoload
(defun note-search-daily-subnote (title)
  "Add a sub-note with heading TITLE to today's daily note.
Asks for TITLE, then opens a buffer for the content; saving it (C-s, :w,
C-c C-c) appends `### TITLE' with a [time:: HH:MM] line and the content
to the daily note's Yournal section, like smarthistory's create-note
dialog.  [[links]] and #tags from the content are added to the heading."
  (interactive (list (read-string "Sub-note title: ")))
  (let ((buf (generate-new-buffer "note-search-daily-subnote")))
    (with-current-buffer buf
      (when (fboundp 'markdown-mode) (markdown-mode))
      (setq buffer-file-name (expand-file-name "note-search-daily-subnote.md"
                                               temporary-file-directory))
      (add-hook 'write-contents-functions #'note-search--capture-submit nil t)
      (note-search-capture-mode 1)
      (setq note-search--capture-title title)
      (setq header-line-format
            (format "### %s   (save: C-c C-c or :w, discard: C-c C-k)" title))
      (set-buffer-modified-p nil))
    (pop-to-buffer buf '(display-buffer-below-selected))
    (note-search--enter-insert)))

;;;; URL / JIRA issue at point -> note link

(defun note-search--url-at-point ()
  "Return (URL BEG END) for the markdown link or bare URL at point."
  (let ((pos (point)) (eol (line-end-position)) found)
    (save-excursion
      (goto-char (line-beginning-position))
      (while (and (not found) (re-search-forward "\\[[^]\n]*\\](\\([^)\n]+\\))" eol t))
        (when (and (>= pos (match-beginning 0)) (< pos (match-end 0)))
          (setq found (list (string-trim (match-string-no-properties 1) "<" ">")
                            (match-beginning 0) (match-end 0)))))
      (goto-char (line-beginning-position))
      (while (and (not found) (re-search-forward "https?://[^] \t\n)]+" eol t))
        (when (and (>= pos (match-beginning 0)) (< pos (match-end 0)))
          (setq found (list (match-string-no-properties 0)
                            (match-beginning 0) (match-end 0))))))
    found))

(defun note-search--jira-key-at-point ()
  "Return (KEY BEG END) for the JIRA issue key at point."
  (save-excursion
    (let* ((beg (progn (skip-chars-backward "A-Za-z0-9-") (point)))
           (end (progn (skip-chars-forward "A-Za-z0-9-") (point)))
           (word (buffer-substring-no-properties beg end))
           (case-fold-search nil))
      (when (string-match-p "\\`[A-Z]+-[0-9]+\\'" word)
        (list word beg end)))))

;;;###autoload
(defun note-search-document-to-link ()
  "Turn the URL or JIRA key at point into a note and replace it with a [[link]]."
  (interactive)
  (let ((dir (directory-file-name (note-search-notes-dir))))
    (if-let* ((url (note-search--url-at-point)))
        (pcase-let ((`(,src ,beg ,end) url))
          (message "Converting URL: %s" src)
          (redisplay)
          (pcase-let ((`(,code . ,out) (note-search--run "convert" src "-o" dir)))
            (unless (eq code 0) (user-error "Failed to convert URL: %s" (string-trim out)))
            (unless (string-match "Successfully created note:[ \t]*\\([^\n]+\\)" out)
              (user-error "Could not parse convert output: %s" (string-trim out)))
            (let* ((file (string-trim (replace-regexp-in-string
                                       "[ \t]+(type:.*" "" (match-string 1 out))))
                   (name (note-search--note-name file)))
              (when (string-empty-p name)
                (user-error "Could not extract note name from path: %s" file))
              (save-excursion
                (delete-region beg end)
                (goto-char beg)
                (insert "[[" (downcase name) "]]"))
              (message "Converted to [[%s]]: %s" name file))))
      (pcase-let ((`(,key ,beg ,end) (or (note-search--jira-key-at-point)
                                          (user-error "No URL or JIRA issue found under cursor"))))
        (message "Fetching JIRA issue: %s" key)
        (redisplay)
        (pcase-let ((`(,code . ,out) (note-search--run "jira-issue" key "-o" dir)))
          (unless (eq code 0) (user-error "Failed to fetch JIRA issue: %s" (string-trim out)))
          (save-excursion
            (delete-region beg end)
            (goto-char beg)
            (insert "[[" key "]]"))
          (message "Converted %s to link and saved to jira/" key))))))

;;;; Browser history

;;;###autoload
(defun note-search-browser-history (date days)
  "Import browser history for DATE and the DAYS before it, then open the note."
  (interactive (list (read-string "Date (YYYY-MM-DD): " (note-search--date "%Y-%m-%d"))
                     (read-number "Days: " 1)))
  (pcase-let ((`(,code . ,out) (note-search--run "browser-history" date
                                                 "-o" (directory-file-name (note-search-notes-dir))
                                                 "-n" (number-to-string days))))
    (unless (eq code 0) (user-error "Failed to import browser history: %s" (string-trim out)))
    (if (string-match "Successfully created browser history note: \\([^\n]+\\)" out)
        (find-file (string-trim (match-string 1 out)))
      (message "Browser history imported: %s" (string-trim out)))))

;;;; Exec blocks

(defconst note-search--exec-start-re "^```\\([[:alnum:]_]*\\)[ \t]*exec"
  "Opening fence of an exec block (```exec, ```bash exec, ...).")

(defun note-search--exec-blocks ()
  "Return exec blocks as plists (:start :end :command-line :command :has-output).
Line numbers are 1-based."
  (save-excursion
    (goto-char (point-min))
    (let ((lnum 0) blocks start cmd-line cmd output)
      (while (not (eobp))
        (cl-incf lnum)
        (let ((line (buffer-substring-no-properties (line-beginning-position)
                                                    (line-end-position))))
          (cond
           ((string-match-p note-search--exec-start-re line)
            (setq start lnum cmd-line nil cmd nil output nil))
           ((and start (string= line "```"))
            (when cmd
              (push (list :start start :end lnum :command-line cmd-line
                          :command cmd :has-output output)
                    blocks))
            (setq start nil))
           ((and start (not cmd) (not (string-match-p "\\`[ \t]*\\'" line)))
            (setq cmd line cmd-line lnum))
           ((and start (string-search note-search-exec-output-marker line))
            (setq output t))))
        (forward-line 1))
      blocks)))

(defun note-search--exec-expand (cmd)
  "Expand {{note}}, {{file}} and {{today}} in CMD."
  (let ((file (or buffer-file-name "")))
    (thread-last cmd
                 (string-replace "{{note}}" (note-search--sh-quote (note-search--note-name file)))
                 (string-replace "{{file}}" (note-search--sh-quote file))
                 (string-replace "{{today}}" (note-search--date "%Y-%m-%d")))))

(defun note-search--heading-level-before (lnum)
  "Level of the last markdown heading before line LNUM, or 0."
  (save-excursion
    (goto-char (point-min))
    (forward-line (1- lnum))
    (if (re-search-backward "^\\(#+\\) " nil t)
        (length (match-string 1))
      0)))

(defun note-search-exec-process ()
  "Run exec blocks that have no output yet and insert their output."
  (interactive)
  (let ((blocks (note-search--exec-blocks)))
    ;; Blocks come last-first, so inserting does not shift later blocks.
    (dolist (block blocks)
      (unless (plist-get block :has-output)
        (let* ((output (string-trim-right
                        (shell-command-to-string
                         (concat (note-search--exec-expand (plist-get block :command)) " 2>&1"))
                        "\n+"))
               (level (note-search--heading-level-before (plist-get block :start)))
               (lines (split-string output "\n"))
               (lines (if (> level 0)
                          (mapcar (lambda (l)
                                    (if (string-match-p "\\`#+ " l)
                                        (concat (make-string level ?#) l)
                                      l))
                                  lines)
                        lines)))
          (save-excursion
            (goto-char (point-min))
            (forward-line (plist-get block :command-line))
            (insert note-search-exec-output-marker "\n")
            (unless (string-empty-p output)
              (insert (string-join lines "\n") "\n"))))))
    blocks))

(defun note-search-exec-cleanup ()
  "Remove generated output from all exec blocks."
  (interactive)
  (save-excursion
    (goto-char (point-min))
    (let (in-block)
      (while (not (eobp))
        (let ((line (buffer-substring-no-properties (line-beginning-position)
                                                    (line-end-position))))
          (cond
           ((string-match-p note-search--exec-start-re line)
            (setq in-block t)
            (forward-line 1))
           ((and in-block (string= line "```"))
            (setq in-block nil)
            (forward-line 1))
           ((and in-block (string-search note-search-exec-output-marker line))
            (let ((beg (line-beginning-position)))
              (while (and (not (eobp))
                          (not (string= (buffer-substring-no-properties
                                         (line-beginning-position) (line-end-position))
                                        "```")))
                (forward-line 1))
              (delete-region beg (point))))
           (t (forward-line 1))))))))

;;;###autoload
(defun note-search-exec-toggle ()
  "Run exec blocks, or remove their output if there is any."
  (interactive)
  (unless (note-search--markdown-file-p) (user-error "Not a markdown file"))
  (let ((blocks (note-search--exec-blocks)))
    (cond
     ((null blocks) (message "No exec blocks found"))
     ((seq-some (lambda (b) (plist-get b :has-output)) blocks)
      (note-search-exec-cleanup)
      (message "Exec output removed"))
     (t (note-search-exec-process)
        (message "Markdown exec blocks processed")))))

;;;; Frontmatter `updated:'

(defun note-search-update-frontmatter ()
  "Set `updated:' in the YAML frontmatter to now.  No-op without frontmatter."
  (save-excursion
    (save-restriction
      (widen)
      (goto-char (point-min))
      (when (looking-at "---$")
        (forward-line 1)
        (let ((body-start (point))
              (line (concat "updated: " (format-time-string note-search-frontmatter-format))))
          (when (re-search-forward "^---$" nil t)
            (let ((close (line-beginning-position)))
              (goto-char body-start)
              (if (re-search-forward "^updated[ \t]*:.*$" close t)
                  (replace-match line t t)
                (goto-char close)
                (insert line "\n")))))))))

;;;; @ and # completion

(defvar note-search--names-cache nil
  "Note names (lowercase), newest first, for @ completion.
Source code files are left out: nobody links to them by name.")

(defvar note-search--names-sources nil
  "Hash table from the names in `note-search--names-cache' to their sources.")

(defvar note-search--tags-cache nil
  "(SOURCES . TAGS), the tags of the active sources for # completion in notes.")

(defvar note-search--names-process nil)
(defvar note-search--names-timer nil)

(defun note-search--source-dirs ()
  "List of (NAME . DIRECTORY) of all data sources."
  (delq nil (mapcar (lambda (line)
                      (pcase (split-string line "\t")
                        (`(,name ,dir . ,_) (cons name (file-name-as-directory dir)))))
                    (note-search--lines "sources"))))

(defun note-search--set-names (lines dirs)
  "Fill the @ completion cache from \"FILE<TAB>TYPE<TAB>LANGUAGE\" LINES.
Source code files are left out.  DIRS is from `note-search--source-dirs'."
  (let ((sources (make-hash-table :test #'equal)) names)
    (dolist (line lines)
      (pcase-let ((`(,file ,type ,language) (split-string line "\t")))
        (unless (and (equal type "code") (not (member language '(nil ""))))
          (let ((name (downcase (note-search--note-name file)))
                (source (car (seq-find (lambda (dir) (string-prefix-p (cdr dir) file)) dirs))))
            (push name names)
            (cl-pushnew source (gethash name sources) :test #'equal)))))
    (setq note-search--names-sources sources
          note-search--names-cache (delete-dups (nreverse names)))))

(defun note-search--names (&optional more)
  "Note names in the active sources, those a search is limited to, and MORE.
A search in one source can be for links to notes of another active one."
  (let ((active (default-toplevel-value 'note-search-sources)))
    (if (not (and active note-search-sources note-search--names-sources))
        note-search--names-cache
      (let ((sources (append active note-search-sources more)))
        (seq-filter (lambda (name)
                      (seq-intersection (gethash name note-search--names-sources) sources))
                    note-search--names-cache)))))

(defun note-search-refresh-names ()
  "Rebuild the @ completion cache in the background, and drop that for #."
  (interactive)
  (unless (process-live-p note-search--names-process)
    (let ((buf (generate-new-buffer " *note-search-names*"))
          (default-directory (note-search-notes-dir))
          (dirs (note-search--source-dirs)))
      (setq note-search--names-process
            (make-process
             :name "note-search-names"
             :command (append (list note-search-command) (note-search--base-args)
                              '("notes" "--sort" "modified" "--absolute-path"
                                "--format" "{filename}\t{attr:type}\t{attr:language}"))
             :buffer buf
             :stderr (get-buffer-create " *note-search-names-stderr*")
             :noquery t
             :sentinel
             (lambda (proc _event)
               (unless (process-live-p proc)
                 (when (zerop (process-exit-status proc))
                   (setq note-search--tags-cache nil)
                   (note-search--set-names
                    (with-current-buffer buf (split-string (buffer-string) "\n" t)) dirs))
                 (kill-buffer buf))))))))

(defun note-search--schedule-refresh ()
  "Refresh the name cache shortly (once per burst of saves)."
  (when (timerp note-search--names-timer) (cancel-timer note-search--names-timer))
  (setq note-search--names-timer (run-with-idle-timer 0.5 nil #'note-search-refresh-names)))

(defun note-search--names-table (string pred action)
  "Completion table of note names, keeping newest-first order."
  (if (eq action 'metadata)
      '(metadata (category . note-search-note)
                 (display-sort-function . identity)
                 (cycle-sort-function . identity))
    (complete-with-action action (note-search--names) string pred)))

(defun note-search--as-typed (string candidates)
  "Those CANDIDATES that start with STRING in any case, with STRING as typed.
Completion while typing needs the exact text as a start."
  (let ((len (length string)))
    (delete-dups
     (mapcar (lambda (cand) (concat string (substring cand len)))
             (seq-filter (lambda (cand) (string-prefix-p string cand t)) candidates)))))

(defun note-search--name-aliases (string)
  "Names with a later word starting with STRING, as \"WORD... (NAME)\".
Completion while typing offers only what starts with the typed text."
  ;; STRING may already be such a completed text.
  (let ((re (concat "[ _-]" (regexp-quote (car (split-string string " (")))))
        (case-fold-search t))
    (delq nil (mapcar (lambda (name)
                        (when-let* ((pos (string-match re name)))
                          (format "%s (%s)" (substring name (1+ pos)) name)))
                      (note-search--names)))))

(defun note-search--alias-name (choice)
  "The note name that CHOICE, from `note-search--at-table', stands for."
  (let ((choice (downcase choice)))
    (if (and (not (member choice note-search--names-cache))
             (string-match " (\\(.*\\))\\'" choice)
             (member (match-string 1 choice) note-search--names-cache))
        (match-string 1 choice)
      choice)))

(defun note-search--at-table (string pred action)
  "Like `note-search--names-table', but also find names by a later word."
  (if (or (string-empty-p string) (eq action 'metadata) (eq (car-safe action) 'boundaries))
      (note-search--names-table string pred action)
    (complete-with-action
     action (note-search--as-typed string (append (note-search--names)
                                                  (note-search--name-aliases string)))
     string pred)))

(defun note-search-at-capf ()
  "Complete @name to [[name]]."
  (let* ((end (point))
         (beg (save-excursion (skip-chars-backward "[:alnum:]_-") (point))))
    (when (and (eq (char-before beg) ?@)
               (let ((prev (char-before (1- beg))))
                 (or (null prev) (not (string-match-p "[[:alnum:]_-]" (string prev))))))
      (unless note-search--names-cache (note-search-refresh-names))
      (list beg end #'note-search--at-table
            :exclusive 'no
            :company-prefix-length t
            :annotation-function (lambda (_) " note")
            :exit-function
            (lambda (name status)
              (when (eq status 'finished)
                (let ((start (- (point) (length name) 1)))
                  (when (eq (char-after start) ?@)
                    (delete-region start (point))
                    (insert "[[" (note-search--alias-name name) "]]")))))))))

(defun note-search--active-tags ()
  "Tags of the active sources."
  (unless (and note-search--tags-cache
               (equal (car note-search--tags-cache) note-search-sources))
    (setq note-search--tags-cache (cons note-search-sources (note-search-tags))))
  (cdr note-search--tags-cache))

(defun note-search--active-tags-table (string pred action)
  "Completion table of the tags of the active sources."
  (complete-with-action action (note-search--as-typed string (note-search--active-tags))
                        string pred))

(defun note-search-tag-capf ()
  "Complete #tag in a note, except in code blocks."
  (let* ((end (point))
         (beg (save-excursion (skip-chars-backward "[:alnum:]_/-") (point)))
         (prev (char-before (1- beg))))
    (when (and (eq (char-before beg) ?#)
               (or (null prev) (memq prev '(?\s ?\t ?\n ?\( ?\" ?\' ?,)))
               (not (and (derived-mode-p 'markdown-mode)
                         (markdown-code-block-at-point-p))))
      (list beg end #'note-search--active-tags-table
            :exclusive 'no
            :company-prefix-length t
            :annotation-function (lambda (_) " tag")
            :exit-function
            (lambda (tag _status)
              ;; The tag as it is written elsewhere.
              (when-let* ((tags (note-search--active-tags))
                          ((not (member tag tags)))
                          (known (car (member-ignore-case tag tags))))
                (delete-region (- (point) (length tag)) (point))
                (insert known)))))))

(defun note-search--tags-table (string pred action)
  "Completion table of all tags."
  (unless note-search--query-tags (setq note-search--query-tags (note-search-tags)))
  (complete-with-action action note-search--query-tags string pred))

(defun note-search--cached-values (attr)
  "Values of attribute ATTR, cached in `note-search--query-values'."
  (or (cdr (assoc attr note-search--query-values))
      (let ((values (note-search-attribute-values attr)))
        (push (cons attr values) note-search--query-values)
        values)))

(defvar note-search--values-attr nil
  "Attribute whose values `note-search--values-table' completes.")

(defun note-search--values-table (string pred action)
  "Completion table of the values of `note-search--values-attr', without [[ ]]."
  (complete-with-action
   action (delete-dups (mapcar (lambda (v) (replace-regexp-in-string "\\[\\[\\|]]" "" v))
                               (note-search--cached-values note-search--values-attr)))
   string pred))

(defun note-search--note-key-capf ()
  "Complete `#tag', `@note' and the value after `attr:' in the
`note-search-open-note' input, in the picker's key form."
  (let ((input (buffer-substring-no-properties (minibuffer-prompt-end) (point))))
    (if (string-match "\\(?:\\`\\|\\s-\\)!?\\([#@]\\)\\(\\S-*\\)\\'" input)
        (let ((tag (equal (match-string 1 input) "#")))
          (unless (or tag note-search--names-cache) (note-search-refresh-names))
          (list (- (point) (length (match-string 2 input))) (point)
                (delete-dups (mapcar #'note-search--key
                                     (if tag (or note-search--query-tags
                                                 (setq note-search--query-tags (note-search-tags)))
                                       (note-search--names
                                        (plist-get (note-search--parse-search input) :sources)))))
                :annotation-function (lambda (_) (if tag " tag" " note"))))
      (when (string-match "\\(?:\\`\\|\\s-\\)!?\\([^#@!:[:space:]][^:[:space:]]*\\):\\(\\S-*\\)\\'" input)
      (let ((attr (match-string 1 input)))
        (list (- (point) (length (match-string 2 input))) (point)
              (delete-dups (mapcar #'note-search--key (note-search--cached-values attr)))
              :annotation-function (lambda (_) (concat " " attr))))))))

(defun note-search--query-minibuffer-setup ()
  "Turn on @/# completion in the `note-search-list' minibuffer.
Only this completion: the global functions (dabbrev, files, snippets)
would pop up on every plain word."
  (setq-local completion-at-point-functions (list #'note-search-query-capf)))

(defvar-local note-search--query-styles-done nil)

(defun note-search--query-styles ()
  "Let the @/# tables use the normal completion styles in this minibuffer.
consult's `consult--split' style hands the whole input to note_search and
matches every candidate.  consult installs it after our setup hook, so
wrap it on first use."
  (unless note-search--query-styles-done
    (setq note-search--query-styles-done t)
    (when-let* ((split (cdr (assq 'consult--split completion-styles-alist))))
      (let ((styles (default-value 'completion-styles))
            (ours '(note-search--names-table note-search--tags-table
                    note-search--values-table note-search--sources-table
                    note-search--search-names-table note-search--search-tags-table
                    note-search--search-values-table note-search--times-table
                    note-search--attribute-names-table)))
        (setq-local completion-styles-alist
                    (cons (list 'consult--split
                                (lambda (str table pred point)
                                  (if (memq table ours)
                                      (let ((completion-styles styles))
                                        (completion-try-completion str table pred point))
                                    (funcall (nth 0 split) str table pred point)))
                                (lambda (str table pred point)
                                  (if (memq table ours)
                                      (let ((completion-styles styles))
                                        (completion-all-completions str table pred point))
                                    (funcall (nth 1 split) str table pred point)))
                                "")
                          completion-styles-alist))))))

(defun note-search-query-capf ()
  "Complete @note, #tag, attr:value and [attr:value] in a `note-search-list' query.
A note name that `@' cannot hold (e.g. with spaces) becomes [[name]]."
  (or (note-search--attr-value-capf) (note-search--at-tag-capf)
      (and (minibufferp) (note-search--attribute-capf))))

(defun note-search--sources-table (string pred action)
  "Completion table of the data sources."
  (complete-with-action
   action (or (cdr (assoc 'sources note-search--query-values))
              (let ((names (note-search--source-names)))
                (push (cons 'sources names) note-search--query-values)
                names))
   string pred))

(defun note-search--underscored (names)
  "NAMES with spaces as underscores, which note_search treats as the same."
  (delete-dups (mapcar (lambda (name) (string-replace " " "_" name)) names)))

(defun note-search--search-names-table (string pred action)
  "Like `note-search--names-table', with underscores instead of spaces.
A name with a comma, which separates names, is left out."
  (if (eq action 'metadata)
      (note-search--names-table string pred action)
    (complete-with-action
     action (seq-remove (lambda (name) (string-search "," name))
                        (note-search--underscored
                         (note-search--names note-search--query-sources)))
     string pred)))

(defun note-search--search-tags-table (string pred action)
  "Like `note-search--tags-table', with underscores instead of spaces."
  (note-search--tags-table "" nil 'metadata) ; fills the cache
  (complete-with-action action (note-search--underscored note-search--query-tags) string pred))

(defun note-search-search-complete ()
  "Complete the filter before point, such as #tag, @note, in:source or type:type.
After a colon alone, complete the name of an attribute."
  (interactive)
  (if (run-hook-with-args-until-success 'completion-at-point-functions)
      (completion-at-point)
    (minibuffer-message "Completes #tag, @note, in:source, attribute:value and :attribute")))

(defun note-search--search-values-table (string pred action)
  "Like `note-search--values-table', with underscores instead of spaces.
A value with a comma, which separates values, is left out."
  (let ((completion-ignore-case t))
    (complete-with-action
     action (seq-remove (lambda (value) (string-search "," value))
                        (note-search--underscored
                         (all-completions "" #'note-search--values-table)))
     string pred)))

(defconst note-search--times
  '(("<1d" . "last 24 hours") ("<7d" . "last 7 days") ("<1m" . "last month")
    ("<1y" . "last year") (">1y" . "more than a year ago") ("today") ("yesterday")
    ("this_week") ("last_week") ("this_month") ("last_month") ("this_year") ("last_year"))
  "Times to complete, with explanations.")

(defun note-search--times-table (string pred action)
  "Completion table of times; after a number, of the units."
  (if (eq action 'metadata)
      '(metadata (display-sort-function . identity) (cycle-sort-function . identity))
    (complete-with-action
     action (if (string-match-p "\\`\\(?:[<>]=?\\)?[0-9]\\{1,3\\}\\'" string)
                (mapcar (lambda (unit) (concat string unit)) '("d" "w" "m" "y" "h"))
              (mapcar #'car note-search--times))
     string pred)))

(defun note-search--attribute-names-table (string pred action)
  "Completion table of the attributes, each with a colon."
  (let ((completion-ignore-case t))
    (complete-with-action
     action (mapcar (lambda (name) (concat name ":")) (note-search--attribute-names))
     string pred)))

(defun note-search--attribute-capf ()
  "Complete the value in `attribute:value' before point, or `:name'.
Attributes whose values are dates complete times like `<7d'."
  (let ((input (buffer-substring-no-properties
                (if (minibufferp) (minibuffer-prompt-end) (pos-bol)) (point))))
    (cond
     ((string-match "\\(?:\\`\\|[[:space:](]\\):\\([^:[:space:]]*\\)\\'" input)
      (when (minibufferp) (note-search--query-styles))
      (list (- (point) (length (match-string 1 input))) (point)
            #'note-search--attribute-names-table
            :annotation-function (lambda (_) " attribute")
            :exit-function (lambda (name _status)
                             (let ((colon (- (point) (length name) 1)))
                               (when (eq (char-after colon) ?:)
                                 (delete-region colon (1+ colon)))))))
     ((string-match "\\(?:\\`\\|[[:space:](]\\)[!-]?\\([^][#@:\"[:space:](]+\\):\\(?:\\S-*,\\)?\\([^,:/[:space:]]*\\)\\'"
                    input)
      (let ((beg (- (point) (length (match-string 2 input))))
            (name (car (note-search--attribute (concat (match-string 1 input) ":")))))
        (when name
          (when (minibufferp) (note-search--query-styles))
          (let ((values (unless (member name note-search--file-times)
                          (note-search--cached-values name))))
            (setq note-search--values-attr name)
            (if (or (null values)
                    (> (* 2 (seq-count (lambda (value)
                                         (string-match-p "\\`[0-9]\\{4\\}-[0-9][0-9]-[0-9][0-9]" value))
                                       values))
                       (length values)))
                (list beg (point) #'note-search--times-table
                      :annotation-function
                      (lambda (time)
                        (concat " " (or (cdr (assoc time note-search--times)) "time"))))
              (list beg (point) #'note-search--search-values-table
                    :annotation-function (lambda (_) (concat " " name)))))))))))

(defun note-search--search-capf ()
  "Complete a filter in a `note-search-search' input.
That is @note, #tag, in:source, type:type or attribute:value.
Tags and types are those of the sources that the input searches."
  (let* ((input (buffer-substring-no-properties
                 (if (minibufferp) (minibuffer-prompt-end) (pos-bol)) (point)))
         (note-search-sources
          (or (seq-intersection (plist-get (note-search--parse-search input) :sources)
                                (all-completions "" #'note-search--sources-table))
              note-search-sources)))
    (unless (equal note-search-sources note-search--query-sources)
      (setq note-search--query-sources note-search-sources
            note-search--query-tags nil
            note-search--query-values (seq-filter (lambda (entry) (memq (car entry) '(sources attributes)))
                                                  note-search--query-values)))
    (let ((capf
           (when (string-match "\\(?:\\`\\|\\s-\\)\\([#@]\\|in:\\|type:\\)\\(?:\\S-*,\\)?\\([^,[:space:]]*\\)\\'"
                               input)
             (let ((beg (- (point) (length (match-string 2 input))))
                   (kind (match-string 1 input)))
               (when (minibufferp) (note-search--query-styles))
               (when (and (equal kind "@") (not note-search--names-cache))
                 (note-search-refresh-names)
                 (with-timeout (2)
                   (while (process-live-p note-search--names-process)
                     (accept-process-output note-search--names-process 0.05))))
               (setq note-search--values-attr "type")
               (pcase-let ((`(,table ,label)
                            (pcase (downcase kind)
                              ("#" '(note-search--search-tags-table " tag"))
                              ("@" '(note-search--search-names-table " note"))
                              ("in:" '(note-search--sources-table " source"))
                              (_ '(note-search--values-table " type")))))
                 (list beg (point) table :annotation-function (lambda (_) label)))))))
      (setq capf (or capf (note-search--attribute-capf)))
      ;; Fill the cache now, while `note-search-sources' is bound.
      (when capf (all-completions "" (nth 2 capf)))
      capf)))

(defun note-search--attr-value-capf ()
  "Complete the value in `[attr:value' before point; finishing adds `]'."
  (let ((input (buffer-substring-no-properties (if (minibufferp) (minibuffer-prompt-end) (pos-bol))
                                               (point))))
    (when (string-match "\\[\\([^][:]+\\):\\([^]]*\\)\\'" input)
      (when (minibufferp) (note-search--query-styles))
      (setq note-search--values-attr (match-string 1 input))
      (let ((attr note-search--values-attr))
        (list (- (point) (length (match-string 2 input))) (point)
              #'note-search--values-table
              :annotation-function (lambda (_) (concat " " attr))
              :exit-function (lambda (_ status)
                               (when (and (eq status 'finished) (not (eq (char-after) ?\])))
                                 (insert "]"))))))))

(defun note-search--at-tag-capf ()
  "Complete @note and #tag in a `note-search-list' query."
  (let* ((end (point))
         (beg (save-excursion (skip-chars-backward "[:alnum:]_/.-") (point)))
         (trigger (char-before beg))
         (prev (and trigger (char-before (1- beg)))))
    (when (and (memq trigger '(?@ ?#))
               (or (null prev) (memq prev '(?\s ?\t ?\())))
      (when (minibufferp) (note-search--query-styles))
      (if (eq trigger ?#)
          (list beg end
                #'note-search--tags-table
                :annotation-function (lambda (_) " tag"))
        (unless note-search--names-cache (note-search-refresh-names))
        (list beg end #'note-search--names-table
              :annotation-function (lambda (_) " note")
              :exit-function
              (lambda (name _status)
                (when (string-match-p "[^[:alnum:]_/.-]" name)
                  (let ((start (- (point) (length name) 1)))
                    (when (eq (char-after start) ?@)
                      (delete-region start (point))
                      (insert "[[" name "]]"))))))))))

;;;; Info panel

(defconst note-search--info-buffer "*note-search-info*")

(defvar-local note-search--info-file nil
  "The note shown in the info panel.")

(define-derived-mode note-search-info-mode special-mode "Note-Info"
  "Fields, tags, links, open todos and backlinks of a note.
RET on a link, backlink or todo opens it; \\[revert-buffer] refreshes."
  (setq-local revert-buffer-function
              (lambda (&rest _) (note-search--info-render note-search--info-file))))

(defun note-search--info-note-p (file)
  "Non-nil if FILE is a markdown note in the notes directory."
  (and file (note-search--markdown-file-p file)
       (file-in-directory-p file (note-search-notes-dir))))

(defun note-search--info-open (button)
  "Open the target of info panel BUTTON in the last used other window."
  (let ((file (button-get button 'note-search-file))
        (line (button-get button 'note-search-line)))
    (select-window (or (get-mru-window nil nil t) (selected-window)))
    (find-file file)
    (when line
      (goto-char (point-min))
      (forward-line (1- line)))))

(defun note-search--info-buttonize (file)
  "Make the link, backlink and todo lines of the info in this buffer buttons.
FILE is the note the info is about."
  (goto-char (point-min))
  (let ((dir (note-search-notes-dir)) section)
    (while (not (eobp))
      (let ((target
             (cond ((looking-at "^\\([A-Z][^:\n]*\\):$")
                    (setq section (match-string 1)) nil)
                   ((and (equal section "Links") (looking-at "^  - .*? -> \\(.+\\)$"))
                    (list (expand-file-name (match-string 1) dir)))
                   ((and (equal section "Backlinks") (looking-at "^  - \\(.+\\)$"))
                    (list (expand-file-name (match-string 1) dir)))
                   ((and (equal section "Open todos") (looking-at "^  \\([0-9]+\\): "))
                    (list file (string-to-number (match-string 1)))))))
        (when target
          (make-text-button (+ (line-beginning-position) 2) (line-end-position)
                            'note-search-file (car target)
                            'note-search-line (cadr target)
                            'action #'note-search--info-open
                            'help-echo "RET: open")))
      (forward-line 1))))

(defun note-search--info-render (file)
  "Fill the info panel buffer with `note_search info' for FILE."
  (let ((output (cdr (note-search--run "info" (file-relative-name file (note-search-notes-dir))))))
    (with-current-buffer (get-buffer-create note-search--info-buffer)
      (unless (derived-mode-p 'note-search-info-mode) (note-search-info-mode))
      (let ((inhibit-read-only t))
        (erase-buffer)
        (insert output)
        (note-search--info-buttonize file)
        (goto-char (point-min)))
      (setq note-search--info-file file))))

(defun note-search--info-follow (&optional _frame)
  "While the info panel is open, show the note of the selected window."
  (if (not (get-buffer-window note-search--info-buffer t))
      (note-search--info-hooks nil)
    (let ((file (buffer-file-name (window-buffer (selected-window)))))
      (when (and (note-search--info-note-p file)
                 (not (equal file (buffer-local-value 'note-search--info-file
                                                      (get-buffer note-search--info-buffer)))))
        (note-search--info-render file)))))

(defun note-search--info-hooks (on)
  "Add (ON non-nil) or remove the hooks that make the info panel follow."
  (dolist (hook '(window-buffer-change-functions window-selection-change-functions))
    (if on (add-hook hook #'note-search--info-follow) (remove-hook hook #'note-search--info-follow))))

;;;###autoload
(defun note-search-info-toggle ()
  "Show or hide a side panel with the current note's info.
While shown it follows the note you are editing."
  (interactive)
  (if-let* ((win (get-buffer-window note-search--info-buffer)))
      (progn (delete-window win) (note-search--info-hooks nil))
    (unless (note-search--info-note-p buffer-file-name)
      (user-error "Buffer is not a note in %s" (note-search-notes-dir)))
    (note-search--info-render buffer-file-name)
    (display-buffer-in-side-window (get-buffer note-search--info-buffer)
                                   '((side . right) (window-width . 0.33)))
    (note-search--info-hooks t)))

;;;; Inline backlinks

(defcustom note-search-backlinks-inline t
  "Non-nil shows the sections linking to a note at the end of its buffer.
The section is read-only and never written to the file."
  :type 'boolean)

(defface note-search-backlinks-header '((t :inherit shadow :weight bold))
  "Face of the backlinks heading and of each linking section's location.")

(defvar-local note-search--backlinks-start nil
  "Marker where the inline backlinks section begins, or nil.")

(defvar-keymap note-search-backlinks-map
  :doc "Keys on the inline backlinks section."
  "RET" #'note-search-backlinks-visit
  "<mouse-2>" #'note-search-backlinks-visit)

(defun note-search--backlink-blocks (file)
  "Sections linking to FILE, as plists from `note_search backlinks --blocks'."
  (pcase-let ((`(,code . ,out)
               (note-search--run "backlinks" "--blocks"
                                 (file-relative-name file (note-search-notes-dir)))))
    (when (and (eq code 0) (string-match "^\\[" out))
      (json-parse-string (substring out (match-beginning 0))
                         :object-type 'plist :array-type 'list))))

(defun note-search--backlinks-format (blocks)
  "Text of the backlinks section for BLOCKS; each line knows its location."
  (let ((dir (note-search-notes-dir)) parts)
    (dolist (b blocks)
      (let* ((file (expand-file-name (plist-get b :filename) dir))
             (start (plist-get b :start_line))
             (crumb (string-replace " > " " › " (plist-get b :breadcrumb)))
             (lines (split-string (string-trim-right (plist-get b :text)) "\n")))
        (push (propertize (format "%s:%d\n" crumb start)
                          'note-search-loc (cons file start)
                          'font-lock-face 'note-search-backlinks-header)
              parts)
        (unless (equal lines '(""))
          (seq-do-indexed
           (lambda (line i)
             ;; No trailing whitespace: cleanup hooks on save must not touch it.
             (push (propertize (concat (string-trim-right (concat "  " line)) "\n")
                               'note-search-loc (cons file (+ start i)))
                   parts))
           lines))
        (push "\n" parts)))
    ;; Don't end with a blank line, which trailing-line cleanup would delete.
    (concat (propertize (format "─── Linked from %d section%s ───\n\n" (length blocks)
                                (if (= (length blocks) 1) "" "s"))
                        'font-lock-face 'note-search-backlinks-header)
            (apply #'concat (nreverse (cdr parts))))))

(defun note-search--backlinks-remove ()
  "Delete the inline backlinks section, leaving the buffer's modified flag."
  (when note-search--backlinks-start
    (let ((inhibit-read-only t) (inhibit-modification-hooks t) (buffer-undo-list t)
          (modified (buffer-modified-p)))
      (delete-region note-search--backlinks-start (point-max))
      (remove-overlays nil nil 'note-search-backlinks t)
      (set-marker note-search--backlinks-start nil)
      (setq note-search--backlinks-start nil)
      (restore-buffer-modified-p modified))))

(defun note-search--backlinks-insert (blocks)
  "Show BLOCKS as a read-only section at the end of the buffer."
  (note-search--backlinks-remove)
  (when blocks
    (save-excursion
      (let ((inhibit-read-only t) (inhibit-modification-hooks t) (buffer-undo-list t)
            (modified (buffer-modified-p)))
        (goto-char (point-max))
        (let ((beg (point)))
          (insert (cond ((bobp) "") ((bolp) "\n") (t "\n\n"))
                  (note-search--backlinks-format blocks))
          ;; Insertion type t: text typed where the section starts goes before it.
          (setq note-search--backlinks-start (copy-marker beg t)))
        (add-text-properties note-search--backlinks-start (point-max)
                             '(read-only t note-search-backlinks t))
        ;; The keys go on an overlay: markdown-mode's font-lock removes
        ;; `keymap' text properties when it refontifies.
        (let ((ov (make-overlay note-search--backlinks-start (point-max) nil t nil)))
          (overlay-put ov 'note-search-backlinks t)
          (overlay-put ov 'keymap note-search-backlinks-map)
          (overlay-put ov 'follow-link t)
          (overlay-put ov 'evaporate t))
        (restore-buffer-modified-p modified)))))

(defun note-search--backlinks-write (start end)
  "Write the buffer without the inline backlinks section.
For `write-region-annotate-functions': START and END are the region being
written; text from the section on is left out."
  (when (and note-search--backlinks-start (not (stringp start)))
    (let ((text (buffer-substring-no-properties
                 (or start (point-min))
                 (min (or end (point-max)) note-search--backlinks-start))))
      ;; write-region writes this buffer instead, then kills it.
      (set-buffer (generate-new-buffer " *note-search-write*" t))
      (insert text)
      (setq-local write-region-post-annotation-function #'kill-buffer)))
  nil)

(defun note-search-backlinks-visit ()
  "Open the note line the backlinks section shows at point."
  (interactive)
  (pcase-let ((`(,file . ,line) (or (get-text-property (point) 'note-search-loc)
                                    (user-error "No backlink here"))))
    (note-search--visit (cons file line))))

(defun note-search-backlinks-refresh ()
  "Show the sections linking to this note at the end of the buffer."
  (interactive)
  (unless (note-search--info-note-p buffer-file-name)
    (user-error "Buffer is not a note in %s" (note-search-notes-dir)))
  (add-hook 'write-region-annotate-functions #'note-search--backlinks-write nil t)
  ;; Reverting replaces the text; take the section out first, then rebuild it.
  (add-hook 'before-revert-hook #'note-search--backlinks-remove nil t)
  (add-hook 'after-revert-hook #'note-search-backlinks-refresh nil t)
  (note-search--backlinks-insert (note-search--backlink-blocks buffer-file-name)))

;;;###autoload
(defun note-search-backlinks-toggle ()
  "Show or hide the inline section of notes linking to this one."
  (interactive)
  (if note-search--backlinks-start
      (progn (note-search--backlinks-remove)
             (remove-hook 'before-revert-hook #'note-search--backlinks-remove t)
             (remove-hook 'after-revert-hook #'note-search-backlinks-refresh t))
    (note-search-backlinks-refresh)
    (unless note-search--backlinks-start (message "No backlinks"))))

(defun note-search--backlinks-auto ()
  "Show inline backlinks for a note when `note-search-backlinks-inline' is set."
  (when (and note-search-backlinks-inline (note-search--info-note-p buffer-file-name))
    (note-search-backlinks-refresh)))

(defun note-search--find-note-file (name)
  "Return the note file named NAME (case, _ and space ignored), or nil.
For a day without a note of that name, return a machine's daily note."
  (let* ((files (note-search--fd (note-search-notes-dir) "--extension" "md"))
         (case-fold-search t)
         (find (lambda (re)
                 (seq-some (lambda (f)
                             (when (string-match-p re f)
                               (expand-file-name f (note-search-notes-dir))))
                           files))))
    (or (funcall find (concat "\\(?:\\`\\|/\\)" (note-search--name-regexp (downcase name))
                              "\\.\\(md\\|markdown\\)\\'"))
        (when (string-match-p "\\`[0-9]\\{4\\}-[0-9]\\{2\\}-[0-9]\\{2\\}\\'" name)
          (setq files (seq-remove (lambda (f) (string-search ".sync-conflict-" f)) (sort files #'string<)))
          (let ((day "\\(?:\\`\\|/\\)daily/\\(?:.*/\\)?"))
            (or (funcall find (concat day (regexp-quote (note-search--day-name name)) "\\.md\\'"))
                (funcall find (concat day name "-[^/]*\\.md\\'"))))))))

;;;###autoload
(defun note-search-open-page (name)
  "Open the note NAME, or an empty buffer for it if it doesn't exist yet.
Candidates are note names and link targets, so a page that is only linked
to can be opened; its buffer then shows just the backlinks, and nothing is
written until you save."
  (interactive
   (list (completing-read "Page: "
                          (delete-dups
                           (append (note-search--note-names)
                                   (seq-remove (lambda (l) (string-match-p "://" l))
                                               (note-search-links)))))))
  (when (string-empty-p name) (user-error "No page given"))
  (find-file (or (note-search--find-note-file name)
                 (expand-file-name (concat name note-search-suffix)
                                   (note-search-notes-dir)))))

;;;; Export

(defun note-search--export-command (file out format)
  "Command line exporting FILE (absolute) to OUT.
FORMAT nil uses `note_search export' (HTML with its stylesheet; the CLI
reads the note from the database).  A FORMAT string uses pandoc."
  (if format
      (append (list "pandoc" "-f" "markdown+wikilinks_title_after_pipe" "--standalone"
                    "--quiet" "-o" out)
              (when (equal format "pdf") (list "--pdf-engine=xelatex"))
              (list file))
    (append (list note-search-command) (note-search--base-args)
            (list "export" (file-relative-name file (note-search-notes-dir)) "-o" out))))

;;;###autoload
(defun note-search-export (&optional format)
  "Export the current note and open the result.
Without prefix: styled HTML via `note_search export'.  It reads the
database, so a change is exported once `import --watch' has picked it up.
With \\[universal-argument]: pick FORMAT (pdf, docx, odt, html) and convert the file with pandoc."
  (interactive (list (when current-prefix-arg
                       (completing-read "Export as: " '("pdf" "docx" "odt" "html") nil t))))
  (unless (note-search--markdown-file-p) (user-error "Buffer is not a markdown note"))
  (when (buffer-modified-p) (save-buffer))
  (let* ((file buffer-file-name)
         (out (expand-file-name (concat (file-name-base file) "." (or format "html"))
                                temporary-file-directory))
         (cmd (note-search--export-command file out format))
         (default-directory (note-search-notes-dir)))
    (with-temp-buffer
      (unless (zerop (apply #'call-process (car cmd) nil t nil (cdr cmd)))
        (user-error "Export failed: %s" (string-trim (buffer-string)))))
    (message "Exported to %s" out)
    (call-process (if (eq system-type 'darwin) "open" "xdg-open") nil 0 nil out)))

;;;; Link insertion

(defun note-search--insert-link-from (prompt dir &rest fd-args)
  "Pick a note below DIR (fd FD-ARGS) and insert a [[link]] to it."
  (let* ((files (apply #'note-search--fd dir fd-args))
         (file (note-search--read-file prompt dir files t))
         (text (concat "[[" (downcase (note-search--note-name file)) "]]  ")))
    (insert text)
    (note-search--enter-insert)))

(defun note-search-insert-link-type (type)
  "Insert a link to an entity of TYPE."
  (note-search--insert-link-from (format "Search %s: " type)
                                 (note-search--type-dir type)
                                 "--max-depth" "1"))

;;;###autoload
(defun note-search-insert-link () "Insert a link to any note." (interactive)
       (note-search--insert-link-from "Search note: " (note-search-notes-dir)))
;;;###autoload
(defun note-search-insert-link-project () "Insert a link to a project." (interactive)
       (note-search-insert-link-type "project"))
;;;###autoload
(defun note-search-insert-link-person () "Insert a link to a person." (interactive)
       (note-search-insert-link-type "person"))
;;;###autoload
(defun note-search-insert-link-company () "Insert a link to a company." (interactive)
       (note-search-insert-link-type "company"))
;;;###autoload
(defun note-search-insert-link-department () "Insert a link to a department." (interactive)
       (note-search-insert-link-type "department"))
;;;###autoload
(defun note-search-insert-link-daily () "Insert a link to a daily note." (interactive)
       (note-search-insert-link-type "daily"))

(defun note-search--insert-link-newer (prompt seconds)
  "Insert a link to a note changed in the last SECONDS, picked with PROMPT."
  (note-search--insert-link-from prompt (note-search-notes-dir) "--newer"
                                 (format-time-string "%Y-%m-%d" (time-subtract nil seconds))))

;;;###autoload
(defun note-search-insert-link-today () "Insert a link to a note changed today." (interactive)
       (note-search--insert-link-from "Search notes (today): " (note-search-notes-dir)
                                      "--newer" (format-time-string "%Y-%m-%d")))
;;;###autoload
(defun note-search-insert-link-week () "Insert a link to a note changed this week." (interactive)
       (note-search--insert-link-newer "Search notes (current week): " (* 7 24 60 60)))
;;;###autoload
(defun note-search-insert-link-4-weeks () "Insert a link to a note changed in 4 weeks." (interactive)
       (note-search--insert-link-newer "Search recent notes (last 4 weeks): " (* 28 24 60 60)))

;;;###autoload
(defun note-search-insert-file-link ()
  "Insert a link to the file the last typed note was started from."
  (interactive)
  (let ((file (plist-get note-search--origin :file)))
    (unless file (user-error "No file to link"))
    (insert (format "[%s](%s)  " (file-name-nondirectory file) file))
    (note-search--enter-insert)))

;;;###autoload
(defun note-search-insert-block ()
  "Insert the lines selected when the last typed note was started, as a code block."
  (interactive)
  (let ((lines (plist-get note-search--origin :lines)))
    (if (not lines)
        (message "No selection")
      (insert (format "```%s\n%s\n```\n" (plist-get note-search--origin :lang)
                      (string-join lines "\n")))))
  (note-search--enter-insert))

(defun note-search-insert-dispatch ()
  "Run a link command if the next key comes quickly, else insert the trigger key."
  (interactive)
  (let* ((event (read-event nil nil note-search-insert-timeout))
         (command (and event (alist-get event note-search-insert-commands))))
    (if command
        (call-interactively command)
      (let ((last-command-event (aref note-search-insert-trigger 0)))
        (self-insert-command 1))
      (when event (push event unread-command-events)))))

;;;; Modes

(defvar-keymap note-search-markdown-mode-map
  :doc "Keymap for `note-search-markdown-mode'.")

(if (or (featurep 'evil) (locate-library "evil"))
    (with-eval-after-load 'evil
      (evil-define-key* 'insert note-search-markdown-mode-map
        note-search-insert-trigger #'note-search-insert-dispatch))
  (keymap-set note-search-markdown-mode-map note-search-insert-trigger
              #'note-search-insert-dispatch))

(defun note-search--before-save ()
  "Clean exec output and update frontmatter before saving a note."
  (when (note-search--markdown-file-p)
    (note-search-exec-cleanup)
    (when note-search-frontmatter-update
      (note-search-update-frontmatter))))

(defvar markdown-regex-wiki-link)
(defvar markdown-enable-wiki-links)
(defvar note-search-markdown-mode)
(declare-function thing-at-point-looking-at "thingatpt")
(declare-function markdown-convert-wiki-link-to-filename "markdown-mode")

(defun note-search--frontmatter-p (pos)
  "Non-nil if POS is in the YAML frontmatter, as recognized by markdown-mode."
  (get-text-property pos 'markdown-yaml-metadata-section))

(defun note-search--match-frontmatter-link (limit)
  "Font-lock matcher for the next [[link]] in the frontmatter before LIMIT."
  (let (found)
    (while (and (not found)
                (re-search-forward "\\(\\[\\[\\)\\([^]\n]+\\)\\(]]\\)" limit t))
      (setq found (note-search--frontmatter-p (match-beginning 0))))
    found))

(defconst note-search--frontmatter-keywords
  '((note-search--match-frontmatter-link (1 'markdown-markup-face prepend)
                                         (2 'markdown-link-face prepend)
                                         (3 'markdown-markup-face prepend)))
  "Font-lock keywords for links that markdown-mode ignores.")

(defun note-search--frontmatter-link-p ()
  "Advice for `markdown-wiki-link-p': accept [[links]] in the frontmatter too.
markdown-mode takes the frontmatter for a code block.  Sets the match data."
  (and note-search-markdown-mode
       markdown-enable-wiki-links
       (note-search--frontmatter-p (point))
       (thing-at-point-looking-at markdown-regex-wiki-link)))

(defun note-search--follow-wiki-link (name &optional other)
  "Advice for `markdown-follow-wiki-link': open the note NAME, wherever it is.
markdown-mode looks only in the current directory.  Return nil to leave the
link to it if it finds the file or there is no such note.
OTHER means in another window."
  (when-let* ((note-search-markdown-mode)
              ((not (file-exists-p (markdown-convert-wiki-link-to-filename name))))
              (file (note-search--find-note-file
                     (note-search--note-name (string-trim name)))))
    (note-search--find-file file other)
    t))

(with-eval-after-load 'markdown-mode
  (advice-add 'markdown-wiki-link-p :after-until #'note-search--frontmatter-link-p)
  (advice-add 'markdown-follow-wiki-link :before-until #'note-search--follow-wiki-link))

(define-minor-mode note-search-markdown-mode
  "Note features in a markdown buffer: @ and # completion, link keys, save hooks."
  :lighter nil
  (if note-search-markdown-mode
      (progn
        ;; Before a language server, which knows fewer tags and is slower.
        (add-hook 'completion-at-point-functions #'note-search-at-capf -10 t)
        (add-hook 'completion-at-point-functions #'note-search-tag-capf -10 t)
        (font-lock-add-keywords nil note-search--frontmatter-keywords 'append)
        (font-lock-flush)
        (add-hook 'before-save-hook #'note-search--before-save nil t)
        (add-hook 'after-save-hook #'note-search--schedule-refresh nil t)
        (when (and note-search-exec-auto-execute (note-search--markdown-file-p))
          (note-search-exec-process))
        (note-search--backlinks-auto))
    (note-search--backlinks-remove)
    (remove-hook 'completion-at-point-functions #'note-search-at-capf t)
    (remove-hook 'completion-at-point-functions #'note-search-tag-capf t)
    (font-lock-remove-keywords nil note-search--frontmatter-keywords)
    (font-lock-flush)
    (remove-hook 'before-save-hook #'note-search--before-save t)
    (remove-hook 'after-save-hook #'note-search--schedule-refresh t)))

;;;###autoload
(define-minor-mode note-search-mode
  "Enable `note-search-markdown-mode' in every markdown buffer."
  :global t
  :group 'note-search
  (dolist (hook '(markdown-mode-hook gfm-mode-hook))
    (if note-search-mode
        (add-hook hook #'note-search-markdown-mode)
      (remove-hook hook #'note-search-markdown-mode)))
  (dolist (buf (buffer-list))
    (with-current-buffer buf
      (when (derived-mode-p 'markdown-mode)
        (note-search-markdown-mode (if note-search-mode 1 -1)))))
  (when note-search-mode
    (note-search--schedule-refresh)))

(provide 'note-search)
;;; note-search.el ends here
