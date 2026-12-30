;;; note-search-test.el --- Tests for note-search.el -*- lexical-binding: t; -*-

;; Run: emacs --batch -L . -L <consult dir> -l note-search-test.el -f ert-run-tests-batch-and-exit

;;; Code:

(require 'ert)
(require 'note-search)

(defmacro note-search-test--with-notes (&rest body)
  "Run BODY with a temporary notes directory bound."
  (declare (indent 0))
  `(let* ((dir (make-temp-file "note-search-test" t))
          (note-search-notes-directory dir))
     ;; Not the name in the config file of whoever runs the tests.
     (cl-letf (((symbol-function 'note-search-machine) #'ignore))
       (unwind-protect (progn ,@body)
         (delete-directory dir t)))))

(defun note-search-test--write (file content)
  (make-directory (file-name-directory file) t)
  (with-temp-file file (insert content)))

;;;; Parsing

(ert-deftest note-search-test-parse-todo-line ()
  (should (equal (note-search--parse-line "\"/n/a b.md\":15 [18:10] do it due: 2026")
                 '("/n/a b.md" 15 "[18:10] do it due: 2026"))))

(ert-deftest note-search-test-parse-note-line ()
  (should (equal (note-search--parse-line "/n/x [y].md [0 todos, 2 links]")
                 '("/n/x [y].md" 1 nil)))
  (should (equal (note-search--parse-line "/n/plain.md") '("/n/plain.md" 1 nil))))

(ert-deftest note-search-test-list-args ()
  (should-not (member "--query" (note-search--list-args "  ")))
  (should (equal (last (note-search--list-args " @emacs #tool startup ") 2)
                 '("--query" "@emacs #tool startup"))))

(ert-deftest note-search-test-list-candidate ()
  (let ((note-search-notes-directory "/n"))
    (let ((cand (note-search--list-candidate "2026-08-14 11:32\tFahrrad\t/n/project/fahrrad.md")))
      (should (string-match-p "\\`2026-08-14 11:32  Fahrrad +project\\'" cand))
      (should (equal (get-text-property 0 'note-search-loc cand) '("/n/project/fahrrad.md" . 1))))
    (should (string-match-p "\\`2026-08-14 11:32  b +a\\'"
                            (note-search--list-candidate "2026-08-14 11:32\t\t/n/a/b.md")))
    (should-not (note-search--list-candidate "No matching notes found."))))

(ert-deftest note-search-test-segment-args ()
  (should (equal (car (note-search--segment-args "")) "segments"))
  (should-not (member "--query" (note-search--segment-args "")))
  (should (equal (last (note-search--segment-args "@x #t w") 2) '("--query" "@x #t w"))))

(ert-deftest note-search-test-segment-candidate ()
  (let ((cand (note-search--segment-candidate
               "2026-08-14 11:16\t12\t/n/p/a.md\tp/a.md > Top\t## Note / some\ttext")))
    (should (equal (substring-no-properties cand) "2026-08-14 11:16  p/a > Top  ## Note / some\ttext"))
    (should (equal (get-text-property 0 'note-search-loc cand) '("/n/p/a.md" . 12))))
  (should (equal (substring-no-properties
                  (note-search--segment-candidate "2026-08-14 11:16\t1\t/n/a.md\ta.md\t# A"))
                 "2026-08-14 11:16  a  # A"))
  (should-not (note-search--segment-candidate "No matching segments found.")))

(ert-deftest note-search-test-ranked-args ()
  (should (equal (seq-take (note-search--ranked-args "db migration") 2)
                 '("search" "db migration")))
  (should (member "--format" (note-search--ranked-args "x"))))

(ert-deftest note-search-test-ranked-search-uses-region ()
  (let (phrase)
    (cl-letf (((symbol-function 'note-search--pick) #'ignore)
              ((symbol-function 'note-search--lines)
               (lambda (&rest args) (setq phrase (cadr args)) '("x")))
              ((symbol-function 'read-string) (lambda (&rest _) "typed words")))
      (with-temp-buffer
        (transient-mark-mode 1)
        (insert "before selected words after")
        (set-mark 8)
        (goto-char 22)
        (activate-mark)
        (call-interactively #'note-search-ranked-search)
        (should (equal phrase "selected words"))
        (should-not (region-active-p))
        (call-interactively #'note-search-ranked-search)
        (should (equal phrase "typed words"))))))

(ert-deftest note-search-test-ranked-candidate ()
  (let ((cand (note-search--ranked-candidate
               "0.0164  6\t/n/daily/a.md\ta.md > Standup\t## Risiken / Über die Migration")))
    (should (equal (get-text-property 0 'note-search-loc cand) '("/n/daily/a.md" . 6)))
    (should (string-match-p "\\`a > Standup  ## Risiken / Über die Migration\\'"
                            (substring-no-properties cand))))
  (should-not (note-search--ranked-candidate "No matching segments found.")))

(ert-deftest note-search-test-search-candidate ()
  (let* ((words (note-search--highlight-regexps "ssh key"))
         (match (note-search--search-candidate
                 "0.0320  73\t/n/it/Mac.md\tit/Mac.md > SSH Setup\t\t## How it works /  / Use the **KEY** / now" words))
         (row (note-search--search-row match t))
         (issue (note-search--search-candidate
                 "0.0299  5\t/j/ENG-1.md\tjira/ENG-1.md > ENG-1 - Broken login > Comments\t\t### [[Bob]] writes on [[2024-01-02]] at 10:00:00+0000 / hi" nil))
         (top (note-search--search-candidate
               "0.0299  1\t/j/ENG-1.md\tjira/ENG-1.md\t\t# ENG-1 - Broken login / text" nil)))
    (should (string-prefix-p "Mac  SSH Setup > How it works  Use the KEY now " row))
    (should (equal (get-text-property 0 'note-search-loc row) '("/n/it/Mac.md" . 73)))
    (dolist (word '("SSH" "KEY"))
      (should (memq 'consult-highlight-match
                    (ensure-list (get-text-property (string-search word row) 'face row)))))
    (should (string-prefix-p "    SSH Setup > " (note-search--search-row match nil)))
    ;; The summary of an issue is its title, and not repeated.
    (should (string-prefix-p "ENG-1 - Broken login  Bob, 2024-01-02  hi "
                             (note-search--search-row issue t)))
    (should (string-prefix-p "ENG-1 - Broken login  text " (note-search--search-row top t))))
  (should-not (note-search--search-candidate "No matching segments found." nil)))

(ert-deftest note-search-test-search-transform ()
  (let* (sent
         (step (funcall (note-search--search-transform
                         (lambda (line) (or (note-search--search-candidate line nil)
                                            (note-search--list-candidate line))))
                        (lambda (action) (push action sent)))))
    (funcall step 'flush)
    (funcall step '("0.9  1\t/n/a.md\ta.md\t\t# One / x" "0.8  5\t/n/b.md\tb.md\t\t# Only / y"))
    (funcall step '("0.7  9\t/n/a.md\ta.md\t\t# Two / z" "No match"))
    (should (equal sent '(flush)))
    (funcall step [indicator finished])
    (should (equal (car sent) [indicator finished]))
    ;; Matches of a note are together, in the order of the best ones.
    (should (equal (mapcar (lambda (row) (replace-regexp-in-string " \\{5,\\}" "|" (string-trim-right row)))
                           (cadr sent))
                   '("a  One  x|/n" "    Two  z" "b  Only  y|/n")))
    (should (equal (mapcar (lambda (cand) (get-text-property 0 'note-search-loc cand)) (cadr sent))
                   '(("/n/a.md" . 1) ("/n/a.md" . 9) ("/n/b.md" . 5))))
    ;; A list of notes stays as it is.
    (funcall step '("2026-01-01 10:00\tT\t/n/a.md" "2026-01-01 09:00\tU\t/n/b.md"))
    (funcall step [indicator finished])
    (should (equal (mapcar (lambda (row) (substring row 0 19)) (cadr sent))
                   '("2026-01-01 10:00  T" "2026-01-01 09:00  U")))))

(ert-deftest note-search-test-search-similarity ()
  (let* ((match (lambda (line similarity)
                  (note-search--search-candidate
                   (format "0.02  %d\t/n/a.md\ta.md\t%s\t# One / x" line similarity) nil)))
         (rows (lambda (&rest similarities)
                 (mapcar (lambda (row) (substring row 0 11))
                         (note-search--search-rows
                          (seq-map-indexed (lambda (s i) (funcall match (1+ i) s)) similarities))))))
    (should (equal (funcall rows "0.61" "" "0.38")
                   '(" 0.61  a  O" "           " " 0.38      ")))
    ;; No column if nothing was compared by meaning, or by an old note_search.
    (should (string-prefix-p "a  One" (car (funcall rows "" ""))))
    (should (string-prefix-p "a  One" (car (funcall rows "{similarity}"))))
    (let ((row (car (note-search--search-rows (list (funcall match 1 "0.61"))))))
      (should (= (string-width row) (note-search--row-width)))
      (should (equal (get-text-property 0 'note-search-loc row) '("/n/a.md" . 1))))))

(defmacro note-search-test-with-attributes (&rest body)
  "Run BODY with some known attributes."
  `(let ((note-search--query-values
          (list (list 'attributes "modified" "created" "status" "people" "Due"))))
     ,@body))

(ert-deftest note-search-test-attribute ()
  (note-search-test-with-attributes
   (should (equal (note-search--attribute "Status:open,done") '("status" "open" "done")))
   (should (equal (note-search--attribute "due:<7d") '("Due" "<7d")))
   (should (equal (note-search--attribute "status:") '("status")))
   (dolist (word '("std::string" "http://x" "status::x" "other:x" "\"status:x\"" "status"))
     (should-not (note-search--attribute word)))
   (dolist (time '("modified:2026" "due:<7d" "due:last_week"))
     (should (note-search--time-filter-p (note-search--attribute time))))
   (dolist (value '("due:2026-12" "status:done" "status:"))
     (should-not (note-search--time-filter-p (note-search--attribute value))))
   (should (note-search--times-valid-p "due:>=2026-12-24,<7d,this_month"))
   (should-not (note-search--times-valid-p "due:soon"))))

(ert-deftest note-search-test-search-attributes ()
  (note-search-test-with-attributes
   (let ((note-search-sources nil) (note-search-result-types nil))
     (let ((args (note-search--search-args "ssh status:open,done modified:<7d \"status:x\" people:")))
       (should (equal (seq-take args 2) '("search" " ssh status:x")))
       (should (equal (cadr (member "--filter" args)) "status:open,done modified:<7d")))
     ;; A query replaces --tags and --links.
     (let ((args (note-search--search-args "modified:<7d #a @b_c")))
       (should (equal (car args) "notes"))
       (should (equal (cadr (member "--query" args)) "modified:<7d #a [[b_c]]"))
       (should-not (member "--tags" args)))
     (should-not (note-search--search-args "status:"))
     (should (equal (note-search--region-words "a status:done x:y") "a \"status:done\" x:y")))))

(ert-deftest note-search-test-attribute-capf ()
  (note-search-test-with-attributes
   (cl-letf (((symbol-function 'note-search-attribute-values)
              (lambda (attr) (if (equal attr "Due") '("2026-01-02" "2026-01-03") '("In Work" "Done" "a, b")))))
     (pcase-dolist (`(,input ,typed ,some)
                    '(("x status:" "" ("In_Work" "Done"))
                      ("status:done,i" "i" ("In_Work" "Done"))
                      ("!people:" "" ("In_Work" "Done"))
                      ("due:" "" ("<1d" "<7d"))
                      ("modified:<" "<" ("<1d" "<7d"))
                      ("x :sta" "sta" ("modified:" "created:"))))
       (with-temp-buffer
         (insert input)
         (let ((res (note-search--attribute-capf)))
           (should (equal (buffer-substring (nth 0 res) (nth 1 res)) typed))
           (should (equal (seq-take (all-completions "" (nth 2 res)) 2) some)))))
     (let ((note-search--values-attr "status"))
       (should (equal (all-completions "in_" #'note-search--search-values-table) '("In_Work"))))
     (should (equal (all-completions "<3" #'note-search--times-table) '("<3d" "<3w" "<3m" "<3y" "<3h")))
     (dolist (input '("std::st" "other:x" "word" "http://x"))
       (with-temp-buffer
         (insert input)
         (should-not (note-search--attribute-capf))))
     ;; A colon alone offers all attributes, in each search.
     (dolist (capf '(note-search--search-capf note-search--note-capf))
       (dolist (input '(":" "ssh key :"))
         (with-temp-buffer
           (insert input)
           (should (equal (all-completions "" (nth 2 (funcall capf)))
                          '("modified:" "created:" "status:" "people:" "Due:"))))))
     ;; The colon that asks for a name disappears.
     (with-temp-buffer
       (insert "x :sta")
       (let ((res (note-search--attribute-capf)))
         (delete-region (nth 0 res) (nth 1 res))
         (insert "status:")
         (funcall (plist-get (nthcdr 3 res) :exit-function) "status:" 'finished)
         (should (equal (buffer-string) "x status:")))))))

(ert-deftest note-search-test-parse-search ()
  (should (equal (note-search--parse-search
                  "ssh #mac,os @tse key [[Harald S]] In:jira,notes type:mail a#b x:y")
                 '(:phrase "ssh key a#b x:y" :tags ("mac" "os") :links ("tse" "Harald S")
                   :sources ("jira" "notes") :types ("mail") :attributes nil)))
  ;; Filters without a value, as while typing them.
  (should (equal (note-search--parse-search "word # in: type:")
                 '(:phrase "word" :tags nil :links nil :sources nil :types nil :attributes nil))))

(ert-deftest note-search-test-search-args ()
  (let ((note-search-sources '("notes")) (note-search-result-types nil))
    (let ((args (note-search--search-args "ssh key")))
      (should (equal (seq-take args 2) '("search" " ssh key")))
      (should (equal (cadr (member "--source" args)) "notes"))
      (should-not (member "--tags" args)))
    (let ((args (note-search--search-args "ssh #a #b @n in:jira type:Bug")))
      (should (equal (seq-take args 2) '("search" " ssh")))
      (should (equal (cadr (member "--tags" args)) "a,b"))
      (should (equal (cadr (member "--links" args)) "n"))
      (should (equal (cadr (member "--source" args)) "jira"))
      (should (equal (cadr (member "--type" args)) "Bug")))
    ;; Without words: the notes.
    (should (equal (car (note-search--search-args "in:jira")) "notes"))
    (should-not (note-search--search-args " in: "))
    (should (equal note-search-sources '("notes")))))

(ert-deftest note-search-test-region-words ()
  (should (equal (note-search--region-words "# Plan for [[my note]]\n@bob #tag type:x a#b")
                 "Plan for my note bob tag type: x a#b"))
  (should (equal (plist-get (note-search--parse-search (note-search--region-words "in:x y")) :sources)
                 nil)))

(ert-deftest note-search-test-search-capf ()
  (let ((note-search-sources '("notes")) note-search--query-tags note-search--query-values
        note-search--query-sources
        (note-search--names-cache '("alex k" "alex_k" "bob" "a, b")))
    (cl-letf (((symbol-function 'note-search--source-names) (lambda () '("notes" "jira")))
              ((symbol-function 'note-search-tags)
               (lambda () (if (equal note-search-sources '("jira")) '("jtag") '("n tag"))))
              ((symbol-function 'note-search-attribute-values)
               (lambda (_) (if (equal note-search-sources '("jira")) '("Bug") '("meeting")))))
      (pcase-dolist (`(,input ,typed ,values)
                     '(("x in:j" "j" ("notes" "jira"))
                       ("in:notes,ji" "ji" ("notes" "jira"))
                       ("type:" "" ("meeting"))
                       ("in:jira type:B" "B" ("Bug"))
                       ("in:jira #j" "j" ("jtag"))
                       ("#n" "n" ("n_tag"))
                       ;; A space in a name is an underscore here.
                       ("word @alex_" "alex_" ("alex_k" "bob"))
                       ("@bob,al" "al" ("alex_k" "bob"))))
        (with-temp-buffer
          (insert input)
          (let ((res (note-search--search-capf)))
            (should (equal (buffer-substring (nth 0 res) (nth 1 res)) typed))
            (should (equal (all-completions "" (nth 2 res)) values)))))
      (with-temp-buffer
        (insert "plain:word")
        (should-not (note-search--search-capf))))))

(ert-deftest note-search-test-search-help-toggles ()
  (cl-letf (((symbol-function 'note-search--source-names) (lambda () '("notes" "jira")))
            ((symbol-function 'note-search-attribute-values) (lambda (_) '("mail"))))
    (note-search-search-help)
    (with-current-buffer note-search--help-buffer
      (should (string-match-p "C-c \\?  hide this help" (buffer-string)))
      (should (string-match-p "SOURCES\n  notes, jira" (buffer-string))))
    (should (get-buffer-window note-search--help-buffer))
    (note-search-search-help)
    (should-not (get-buffer note-search--help-buffer))))

(ert-deftest note-search-test-snippet ()
  (should (equal (note-search--snippet "short text" '("nothing") 50) "short text"))
  (should (equal (note-search--snippet "a long text without it" '("nothing") 12) "a long text…"))
  (let ((text (concat (mapconcat #'identity (make-list 60 "filler") " ") " the needle is in it")))
    (dolist (width '(20 40 100))
      (let ((snippet (note-search--snippet text '("Needle") width)))
        (should (string-match-p "\\`….*needle" snippet))
        (should (<= (string-width snippet) width))))))

(ert-deftest note-search-test-search-uses-region ()
  (let (initial)
    (cl-letf (((symbol-function 'consult--read)
               (lambda (_table &rest options) (setq initial (plist-get options :initial)) nil)))
      (with-temp-buffer
        (transient-mark-mode 1)
        (insert "before selected\n  words after")
        (set-mark 8)
        (goto-char 24)
        (activate-mark)
        (call-interactively #'note-search-search)
        (should (equal initial "selected words"))
        (should-not (region-active-p))
        (call-interactively #'note-search-search)
        (should-not initial)))))

(ert-deftest note-search-test-similar-text ()
  (with-temp-buffer
    (insert "---\ntype: note\n---\n# A\nintro\n## B\n```sh\n# comment\n```\ntail\n## C\nend\n")
    (should (string-prefix-p "# A\nintro" (note-search--similar-text nil)))
    (should (string-suffix-p "## C\nend" (note-search--similar-text nil)))
    (goto-char (point-min))
    (search-forward "tail")
    (should (equal (note-search--similar-text t) "## B\n```sh\n# comment\n```\ntail"))
    ;; Inline backlinks are not part of the note.
    (goto-char (point-max))
    (setq note-search--backlinks-start (copy-marker (point)))
    (save-excursion (insert "# Backlinks\nother note"))
    (should (string-suffix-p "## C\nend" (note-search--similar-text nil)))
    (should (equal (note-search--similar-text t) "## C\nend"))))

(ert-deftest note-search-test-similar ()
  (let ((note-search-sources '("jira")) (note-search-result-types nil) args picked)
    (cl-letf (((symbol-function 'process-file)
               (lambda (_program _in _out _display &rest a)
                 (setq args a)
                 (insert "0.9000  1\t/n/me.md\tme.md\t# Me\n"
                         "0.8123  7\t/n/a.md\ta.md > X\t## X / text\n"
                         "0.7000  1\t/n/a.md\ta.md\t# A\n"
                         "0.6000  3\t/n/b.md\tb.md\t# B\n")
                 0))
              ((symbol-function 'note-search--pick)
               (lambda (_prompt lines _category candidate)
                 (setq picked (mapcar candidate lines)))))
      (with-temp-buffer
        (setq buffer-file-name "/n/me.md")
        (insert "- [ ] starts with a dash")
        (note-search-similar)
        (setq buffer-file-name nil)))
    (should (equal (mapcar #'substring-no-properties picked)
                   '("0.81  a > X  ## X / text" "0.60  b  # B")))
    (should (equal (get-text-property 0 'note-search-loc (car picked)) '("/n/a.md" . 7)))
    ;; Must not look like an option.
    (should (equal (cadr args) " - [ ] starts with a dash"))
    (should (member "--source" args))))

(ert-deftest note-search-test-display-title ()
  (note-search-test--with-notes
    (let ((issue (expand-file-name "jira/ENG-1.md" dir)))
      (note-search-test--write issue "---\ntype: jira\n---\n\n# ENG-1 - Broken login\n\n# Other\n")
      (should (equal (note-search--display-title issue "jira/ENG-1") "ENG-1 - Broken login"))
      (should (equal (note-search--display-title issue "Login") "ENG-1 Login"))
      (should (equal (note-search--display-title "/none/ENG-2.md" "jira/ENG-2") "ENG-2")))
    (pcase-dolist (`(,file ,title ,shown)
                   '(("/n/p/Meeting-2026-07-01-test_cases.md" "p/Meeting-2026-07-01-test_cases"
                      "Meeting 2026-07-01 test cases")
                     ("/n/p/2024-03-04 Weekly.md" "p/2024-03-04 Weekly" "2024-03-04 Weekly")
                     ("/n/p/bernd-otto_wolf.md" "" "bernd-otto wolf")
                     ("/n/p/a.md" "My title" "My title")
                     ("/n/p/my_file.rs" "p/my_file.rs" "my_file.rs")))
      (should (equal (note-search--display-title file title) shown)))))

(ert-deftest note-search-test-plain ()
  (should (equal (note-search--plain
                  "[[markus greil]] writes on [[2024-04-25]] at 10:26:27+0000")
                 "markus greil, 2024-04-25"))
  (should (equal (note-search--plain
                  "**Bold** `x_y`  {noformat}a{noformat} [~har] [text](http://u) [[n|alias]] - [ ] todo %% c %%")
                 "Bold x_y a @har text alias - [ ] todo"))
  ;; Converted documents can have hundreds of thousands of characters on a line.
  (should (< (car (benchmark-run 1 (note-search--plain (string-join (make-list 40000 "abcd") " "))))
             2)))

(ert-deftest note-search-test-folder-and-row ()
  (let ((note-search-notes-directory "/d/notes"))
    (should (equal (note-search--folder "/d/notes/a/b/c.md") "a/b"))
    (should (equal (note-search--folder "/d/notes/c.md") ""))
    (should (equal (note-search--folder "/d/jira/x.md") "jira"))
    (should (equal (note-search--folder "/s/mono/src/x.c") "/s/mono/src"))
    (let ((row (note-search--row (make-string 500 ?x) "/d/jira/x.md")))
      (should (= (string-width row) (note-search--row-width)))
      (should (string-suffix-p "x…  jira" row))))
  (should (equal (note-search--fit "abcdef" 4 t) "…def"))
  (should (equal (note-search--fit "ab" 4) "ab  ")))

(ert-deftest note-search-test-note-candidate ()
  (let* ((note-search-notes-directory "/n")
         (cand (note-search--note-candidate
                "2026-08-14 11:32\t/n/project/tse/m.md\tVisit\t[\"Meeting\"]\t[\"tse\",\"[[tse]]\",\"harald stürmer\"]\t{\"type\":\"meeting\",\"people\":[\"Bernd M.md\"],\"updated\":\"x\",\"aliases\":null}")))
    (should (string-match-p "\\`Visit +meeting +project/tse/m.md  Visit  #meeting @tse @harald_stürmer type:meeting people:bernd_m\\'"
                            cand))
    ;; Only title and type are visible.
    (should (equal (split-string (substring cand 0 (text-property-any 0 (length cand) 'invisible t cand)))
                   '("Visit" "meeting")))
    (should (equal (note-search--note-matched-keys cand "visit @har !x type:me bernd m.md")
                   "@harald_stürmer people:bernd_m"))
    (should (string-match-p "project/tse +2026-08-14\\'" (note-search--note-annotate cand)))
    (should (equal (note-search--note-file cand) "/n/project/tse/m.md")))
  (should-not (note-search--note-candidate "No matching notes found.")))

(ert-deftest note-search-test-highlight-regexps ()
  (should (equal (note-search--highlight-regexps "#meet @tse type:project !draft harald_st a")
                 '("meet" "tse" "project" "harald[_ ]st"))))

(ert-deftest note-search-test-note-filter ()
  (should (equal (note-search--note-filter
                  "Weekly #A,b @Alex_K [[My Note]] in:jira,notes type:Bug !people:x")
                 '(:input "Weekly #a #b @alex_k @my_note type:bug !people:x"
                   :sources ("jira" "notes") :types nil :choices nil :times nil)))
  (should (equal (note-search--note-filter "type:mail,Bug in: #")
                 '(:input "" :sources nil :types ("mail" "bug") :choices nil :times nil)))
  (note-search-test-with-attributes
   (should (equal (note-search--note-filter
                   "x status:Open,done people:al !status:a,b modified:<7d,today !due:last_week due:<3 created:")
                  '(:input "x people:al !status:a !status:b created:" :sources nil :types nil
                    :choices (("status:open" "status:done"))
                    :times ("modified:<7d,today" "!Due:last_week"))))))

(ert-deftest note-search-test-note-picker-attributes ()
  (note-search-test-with-attributes
   (let ((note-search-sources nil) (note-search-result-types nil)
         (note-search-notes-directory "/n")
         note-search--note-cache note-search--note-current calls)
     (cl-letf (((symbol-function 'note-search--lines)
                (lambda (&rest args)
                  (push (cadr (member "--query" args)) calls)
                  '("2026-01-01 10:00\t/n/1.md\tA\t[]\t[]\t{\"status\":\"Open\"}"
                    "2026-01-01 10:00\t/n/2.md\tB\t[]\t[]\t{\"status\":\"In Work\"}"
                    "2026-01-01 10:00\t/n/3.md\tC\t[]\t[]\t{\"status\":\"Done\"}"))))
       (let* ((minibuffer-completion-table #'note-search--note-table)
              (count (lambda (input)
                       (let ((all (let ((completion-styles '(substring)))
                                    (note-search--note-style-all
                                     input minibuffer-completion-table nil (length input)))))
                         (when (consp all) (setcdr (last all) nil))
                         (length all)))))
         (should (= (funcall count "status:open,in_work") 2))
         (should (= (funcall count "modified:<7") 3))
         (should (= (funcall count "!modified:<7d status:done") 1))
         (should (= (funcall count "modified:soon") 0))
         (should (equal (nreverse calls) '(nil " -modified:<7d"))))))))

(ert-deftest note-search-test-note-picker-filters ()
  (let ((note-search-sources '("notes")) (note-search-result-types '("meeting"))
        (note-search-notes-directory "/n")
        note-search--note-cache note-search--note-current note-search--query-values calls)
    (cl-letf (((symbol-function 'note-search--source-names) (lambda () '("notes" "jira")))
              ((symbol-function 'note-search--lines)
               (lambda (&rest _)
                 (push (list note-search-sources note-search-result-types) calls)
                 (if (equal note-search-sources '("jira"))
                     '("2026-01-01 10:00\t/j/1.md\tLogin\t[]\t[]\t{\"type\":\"Bug\"}"
                       "2026-01-01 10:00\t/j/2.md\tLogin\t[]\t[]\t{\"type\":\"Story\"}"
                       "2026-01-01 10:00\t/j/3.md\tLogin\t[]\t[]\t{\"type\":\"Epic\"}")
                   '("2026-01-01 10:00\t/n/a.md\tA\t[\"tse\"]\t[]\t{}")))))
      (let* ((minibuffer-completion-table #'note-search--note-table)
             (find (lambda (input)
                     (let ((all (let ((completion-styles '(substring)))
                                (note-search--note-style-all
                                 input minibuffer-completion-table nil (length input)))))
                       (when (consp all) (setcdr (last all) nil))
                       (mapcar (lambda (cand)
                                 (file-name-base
                                  (car (get-text-property 0 'note-search-loc cand))))
                               all)))))
        (should (equal (funcall find "") '("a")))
        (should (equal (funcall find "#TSE") '("a")))
        (should (equal (funcall find "in:jira") '("1" "2" "3")))
        (should (equal (funcall find "in:jira type:Bug") '("1")))
        (should (equal (funcall find "Login in:jira type:bug,epic") '("1" "3")))
        ;; Not a source.
        (should-not (funcall find "in:ji"))
        ;; `type:' replaces the selected types; every list is read once.
        (should (equal (nreverse calls)
                       '((("notes") ("meeting")) (("jira") ("meeting")) (("jira") nil))))))))

(ert-deftest note-search-test-switch-to-segments-keeps-filters ()
  (let ((note-search-sources '("notes")) got)
    (cl-letf (((symbol-function 'minibuffer-contents-no-properties)
               (lambda () "x #a in:jira type:mail,bug"))
              ((symbol-function 'note-search--leave-picker)
               (lambda (_f query) (setq got (list query note-search-sources note-search--one-time)))))
      (note-search-switch-to-segments)
      (should (equal got '("x #a ([type:mail] OR [type:bug])" ("jira") t)))
      (should (equal note-search-sources '("notes"))))))

(ert-deftest note-search-test-switch-to-segments-keeps-attributes ()
  (note-search-test-with-attributes
   (let (got)
     (cl-letf (((symbol-function 'minibuffer-contents-no-properties)
                (lambda () "x status:open,in_work !status:done modified:<7d"))
               ((symbol-function 'note-search--leave-picker) (lambda (_f query) (setq got query))))
       (note-search-switch-to-segments)
       (should (equal got "x -[status:done] ([status:open] OR [status:in work]) modified:<7d"))))))

(ert-deftest note-search-test-segment-query ()
  (should (equal (note-search--segment-query "@tse  type:meeting people:harald_st !draft #a/b gabl")
                 "@tse [type:meeting] [people:harald st] -draft #a/b gabl")))

(ert-deftest note-search-test-note-query ()
  (should (equal (note-search--note-query "@tse [type:meeting] [people:harald st] -draft [[a b]] x-y gabl")
                 "@tse type:meeting people:harald_st !draft @a_b x-y gabl")))

(ert-deftest note-search-test-open-split-goes-to-line ()
  (let ((file (make-temp-file "ns" nil ".md" "a\nb\nc\n")))
    (unwind-protect
        (save-window-excursion
          (note-search-note-open-split (propertize "x" 'note-search-loc (cons file 3)))
          (should (equal (line-number-at-pos) 3))
          (kill-buffer))
      (delete-file file))))

(ert-deftest note-search-test-export-command ()
  (let ((note-search-notes-directory "/n/")
        (note-search-database nil))
    (should (equal (note-search--export-command "/n/p/a b.md" "/t/a b.html" nil)
                   (list note-search-command "export" "p/a b.md" "-o" "/t/a b.html")))
    (should (equal (note-search--export-command "/n/a.md" "/t/a.pdf" "pdf")
                   '("pandoc" "-f" "markdown+wikilinks_title_after_pipe" "--standalone" "--quiet"
                     "-o" "/t/a.pdf" "--pdf-engine=xelatex" "/n/a.md")))))

(ert-deftest note-search-test-info-buttons ()
  (let ((note-search-notes-directory "/n/"))
    (with-temp-buffer
      (insert "Filename: a.md\nTitle: A\n\nLinks:\n  - tse -> project/tse.md\n  - nowhere\n\n"
              "Open todos:\n  12: fix it\n\nBacklinks:\n  - daily/x.md\n")
      (note-search--info-buttonize "/n/a.md")
      (let (targets)
        (goto-char (point-min))
        (while (forward-button 1 nil nil t)
          (let ((b (button-at (point))))
            (push (list (button-get b 'note-search-file) (button-get b 'note-search-line)) targets)))
        (should (equal (nreverse targets)
                       '(("/n/project/tse.md" nil) ("/n/a.md" 12) ("/n/daily/x.md" nil))))))))

(ert-deftest note-search-test-note-name ()
  (should (equal (note-search--note-name "/a/b/My Note.md") "My Note"))
  (should (equal (note-search--note-name "x.markdown") "x")))

;;;; Templates and paths

(ert-deftest note-search-test-render-template ()
  (let ((tpl (make-temp-file "tpl" nil ".md"
                             "{{title}}|{{name}}|{{type}}|{{ref}}|{{refname}}|{{today}}|{{yesterday}}|{{tomorrow}}|{{month}}|{{year}}|{{date}}|100%")))
    (unwind-protect
        (should (equal (note-search-render-template
                        tpl '(:title "T" :name "n" :type "person" :ref "r_x" :refname "r x")
                        (encode-time (list 0 0 12 1 3 2026)))
                       "T|n|person|r_x|r x|2026-03-01|2026-02-28|2026-03-02|March|2026|Sunday, March 01, 2026|100%"))
      (delete-file tpl))
    (should-not (note-search-render-template "/nonexistent/tpl.md" nil))))

(ert-deftest note-search-test-daily-note-path ()
  (note-search-test--with-notes
    (note-search-test--write (expand-file-name "templates/daily.md" dir) "# {{title}}\n{{cursor}}\n")
    (let ((buf nil))
      (unwind-protect
          (progn
            (note-search-note "daily")
            (setq buf (current-buffer))
            (should (equal buffer-file-name
                           (expand-file-name
                            (format "daily/%s/%s.md"
                                    (note-search--date "%Y/%b")
                                    (note-search--date "%Y-%m-%d"))
                            dir)))
            (should (equal (buffer-string)
                           (format "# %s\n \n" (note-search--date "%Y-%m-%d")))))
        (when buf (with-current-buffer buf (set-buffer-modified-p nil)) (kill-buffer buf))))))

(ert-deftest note-search-test-entity-note-path ()
  (note-search-test--with-notes
    (note-search-test--write (expand-file-name "templates/meeting.md" dir)
                             "{{title}} {{name}} {{type}} {{ref}} {{refname}}")
    (let (buf)
      (unwind-protect
          (cl-letf (((symbol-function 'read-string) (lambda (&rest _) "Kick Off")))
            (note-search--open-or-create "person" "Meeting" "adam varga")
            (setq buf (current-buffer))
            (should (equal buffer-file-name
                           (expand-file-name
                            (format "person/adam_varga/Meeting-%s-kick_off.md"
                                    (note-search--date "%Y-%m-%d"))
                            dir)))
            (should (equal (buffer-string) "Kick Off kick_off person adam_varga adam varga")))
        (when buf (kill-buffer buf))))))

(ert-deftest note-search-test-day-note ()
  (note-search-test--with-notes
    (note-search-test--write (expand-file-name "templates/daily.md" dir) "{{title}} {{date}}")
    (let (buf)
      (unwind-protect
          (progn
            (note-search-day-note "2025-12-24")
            (setq buf (current-buffer))
            (should (equal buffer-file-name (expand-file-name "daily/2025/Dec/2025-12-24.md" dir)))
            (should (equal (buffer-string) "2025-12-24 Wednesday, December 24, 2025")))
        (when buf (kill-buffer buf))))
    (should-error (note-search-day-note "2025-13-01") :type 'user-error)
    (should-error (note-search-day-note "24.12.2025") :type 'user-error)))

(ert-deftest note-search-test-machine-daily-notes ()
  (note-search-test--with-notes
    (note-search-test--write (expand-file-name "templates/daily.md" dir) "# {{title}}\n")
    (let ((before (buffer-list))
          (day (expand-file-name "daily/2025/Dec/" dir)))
      (cl-letf (((symbol-function 'note-search-machine) (lambda () "laptop"))
                ((symbol-function 'note-search--enter-insert) #'ignore))
        (unwind-protect
            (progn
              (note-search-daily)
              (should (string-match-p "/[0-9-]\\{10\\}-laptop\\.md\\'" buffer-file-name))
              (should (string-match-p "\\`# [0-9-]\\{10\\}\n" (buffer-string)))
              (note-search-day-note "2025-12-24")
              (should (equal buffer-file-name (concat day "2025-12-24-laptop.md")))
              (should-not (note-search--same-day-files buffer-file-name))
              (should-error (note-search-same-day) :type 'user-error)
              ;; Links to a day lead to its only note, then to the main one.
              (should (equal (note-search--find-note-file "2025-12-24") buffer-file-name))
              (should-not (note-search--find-note-file "2025-12-23"))
              (dolist (name '("2025-12-24.md" "2025-12-24-desktop.md" "2025-12-25-desktop.md"
                              "2025-12-24.sync-conflict-20251224-101112-ABCDEF7.md"))
                (note-search-test--write (concat day name) name))
              (should (equal (note-search--find-note-file "2025-12-24") (concat day "2025-12-24.md")))
              (should (equal (note-search--find-note-file "2025-12-25") (concat day "2025-12-25-desktop.md")))
              (should (equal (mapcar #'file-name-nondirectory
                                     (note-search--same-day-files buffer-file-name))
                             '("2025-12-24-desktop.md" "2025-12-24.md")))
              (cl-letf (((symbol-function 'completing-read) (lambda (_ names &rest _) (cadr names))))
                (note-search-same-day))
              (should (equal buffer-file-name (concat day "2025-12-24.md"))))
          (mapc #'kill-buffer (seq-difference (buffer-list) before)))))))

(ert-deftest note-search-test-conflicts ()
  (note-search-test--with-notes
    (let ((copy (expand-file-name "a.sync-conflict-20251224-101112-ABCDEF7.md" dir))
          (original (expand-file-name "a.md" dir))
          compared)
      (note-search-test--write copy "copy")
      (cl-letf (((symbol-function 'note-search--lines) (lambda (&rest _) (list (concat copy "\t" original))))
                ((symbol-function 'ediff-files) (lambda (&rest files) (setq compared files))))
        (note-search-conflicts)
        (should (equal buffer-file-name copy))
        (kill-buffer)
        (note-search-test--write original "file")
        (note-search-conflicts)
        (should (equal compared (list original copy))))
      (cl-letf (((symbol-function 'note-search--lines) #'ignore))
        (should-error (note-search-conflicts) :type 'user-error)))))

;;;; Pickers

(ert-deftest note-search-test-find-by-attributes ()
  "Several attribute=value filters are combined into one notes search."
  (let ((pairs (list '("type" . "project") '("status" . "active")))
        (answers (list t nil))
        searched)
    (cl-letf (((symbol-function 'note-search--read-attribute-value)
               (lambda () (pop pairs)))
              ((symbol-function 'y-or-n-p) (lambda (&rest _) (pop answers)))
              ((symbol-function 'note-search-search-notes)
               (lambda (&rest args) (setq searched args))))
      (note-search-find-by-attributes))
    (should (equal searched '(:attributes "type=project,status=active")))))

(ert-deftest note-search-test-empty-result-message ()
  "The CLI's \"No matching notes found.\" line is not a result."
  (let ((script (make-temp-file "fake-ns" nil ".sh"
                                "#!/bin/sh\necho 'No matching notes found.'\n")))
    (unwind-protect
        (let ((note-search-command script)
              (picked nil)
              (shown nil))
          (set-file-modes script #o755)
          (should-not (note-search--lines "notes" "--links" "x"))
          (cl-letf (((symbol-function 'note-search--pick)
                     (lambda (&rest _) (setq picked t)))
                    ((symbol-function 'message)
                     (lambda (fmt &rest args) (setq shown (apply #'format fmt args)))))
            (note-search-search-notes :links "Proj X"))
          (should-not picked)
          (should (equal shown "No notes link to Proj X")))
      (delete-file script))))

(ert-deftest note-search-test-backlink-search-keeps-location ()
  "Selecting a note keeps its file, so the backlink search gets its name."
  (note-search-test--with-notes
    (let ((file (expand-file-name "project/Proj X.md" dir))
          searched)
      (note-search-test--write file "x")
      (cl-letf (((symbol-function 'note-search--read-attribute-value)
                 (lambda () '("type" . "project")))
                ((symbol-function 'note-search--lines)
                 (lambda (&rest _) (list (concat file " [0 todos, 1 links]"))))
                ((symbol-function 'note-search-search-notes)
                 (lambda (&rest args) (setq searched args)))
                ;; The minibuffer returns the chosen text without properties.
                ((symbol-function 'completing-read)
                 (lambda (&rest _) "project/Proj X.md")))
        (note-search-backlink-search))
      (should (equal searched '(:links "Proj X"))))))

;;;; Agenda

(ert-deftest note-search-test-agenda-done ()
  (note-search-test--with-notes
    (let ((file (expand-file-name "project/p.md" dir))
          (date (note-search--date "%Y-%m-%d"))
          (note-search-frontmatter-update nil))
      (note-search-test--write file "# P\n- [ ] first\n- [ ] second\n")
      (with-temp-buffer
        (insert (format "- [ ] second ([p](<%s:3 >))\n" file))
        (goto-char (point-min))
        (note-search-agenda-done)
        (should (equal (buffer-string)
                       (format "- [x] second ([p](<%s:3 >)) ✅ [[%s]]\n" file date))))
      (should (equal (with-temp-buffer (insert-file-contents file) (buffer-string))
                     (format "# P\n- [ ] first\n- [x] second ✅ [[%s]]\n" date)))
      (should-not (find-buffer-visiting file)))))

;;;; Exec blocks

(ert-deftest note-search-test-exec-roundtrip ()
  (with-temp-buffer
    (setq buffer-file-name "/tmp/my note.md")
    (insert "## Sec\n\n```bash exec\n\necho \"# T\"; echo {{note}}\n```\n")
    (note-search-exec-process)
    (should (equal (buffer-string)
                   "## Sec\n\n```bash exec\n\necho \"# T\"; echo {{note}}\n<!-- exec-output -->\n### T\nmy note\n```\n"))
    ;; Second run keeps the existing output.
    (note-search-exec-process)
    (should (= 1 (how-many "exec-output" (point-min) (point-max))))
    (note-search-exec-cleanup)
    (should (equal (buffer-string)
                   "## Sec\n\n```bash exec\n\necho \"# T\"; echo {{note}}\n```\n"))
    (set-buffer-modified-p nil)
    (setq buffer-file-name nil)))

;;;; Frontmatter

(ert-deftest note-search-test-frontmatter ()
  (let ((note-search-frontmatter-format "STAMP"))
    (with-temp-buffer
      (insert "---\ntitle: x\n---\nbody\n")
      (note-search-update-frontmatter)
      (should (equal (buffer-string) "---\ntitle: x\nupdated: STAMP\n---\nbody\n"))
      (let ((note-search-frontmatter-format "NEW"))
        (note-search-update-frontmatter))
      (should (equal (buffer-string) "---\ntitle: x\nupdated: NEW\n---\nbody\n")))
    (with-temp-buffer
      (insert "no frontmatter\n---\n")
      (note-search-update-frontmatter)
      (should (equal (buffer-string) "no frontmatter\n---\n")))
    (with-temp-buffer
      (insert "---\nunclosed\n")
      (note-search-update-frontmatter)
      (should (equal (buffer-string) "---\nunclosed\n")))))

;;;; Links

(ert-deftest note-search-test-replace-links ()
  (cl-letf (((symbol-function 'note-search--note-names)
             (lambda () '("Project X" "x" "adam_varga"))))
    (with-temp-buffer
      (insert "About project-x with Adam Varga, not xylophone. See [[x]] and x.\n")
      (note-search-replace-links)
      (should (equal (buffer-string)
                     "About [[project x]] with [[adam_varga]], not xylophone. See [[x]] and [[x]].\n")))))

(ert-deftest note-search-test-frontmatter-links ()
  (skip-unless (require 'markdown-mode nil t))
  (note-search-test--with-notes
    (let ((markdown-enable-wiki-links t) (note-search-backlinks-inline nil)
          (person (expand-file-name "person/alex k.md" dir))
          (note (expand-file-name "project/a.md" dir)))
      (note-search-test--write person "# Alex\n")
      (note-search-test--write
       note "---\npeople:\n- \"[[Alex K]]\"\ncompany: [[Alex_K]]\n---\n\n[[alex k]]\n\n```\n[[alex k]]\n```\n")
      (cl-letf (((symbol-function 'note-search--fd) (lambda (&rest _) '("project/a.md" "person/alex k.md"))))
        (with-current-buffer (find-file-noselect note)
          (unwind-protect
              (let (links)
                (markdown-mode)
                (note-search-markdown-mode 1)
                (font-lock-ensure)
                (goto-char (point-min))
                (while (re-search-forward "\\[\\[al" nil t)
                  (push (list (and (memq 'markdown-link-face
                                         (ensure-list (get-text-property (point) 'face)))
                                   t)
                              (and (save-excursion (markdown-wiki-link-p)) t)
                              (and (markdown-wiki-link-p)
                                   (save-window-excursion
                                     (save-current-buffer
                                       (markdown-do)
                                       (file-relative-name buffer-file-name dir)))))
                        links))
                ;; Two in the frontmatter, one in the text, none in the code block.
                (should (equal (nreverse links)
                               '((t t "person/alex k.md") (t t "person/alex k.md")
                                 (t t "person/alex k.md") (nil nil nil))))
                (note-search-markdown-mode -1)
                (goto-char (point-min))
                (search-forward "[[Al")
                (should-not (markdown-wiki-link-p)))
            (kill-buffer)
            (when (get-file-buffer person) (kill-buffer (get-file-buffer person)))))))))

(ert-deftest note-search-test-wiki-link-at-point ()
  (with-temp-buffer
    (insert "see [[Foo Bar]] and [[baz]]")
    (goto-char 8)
    (should (equal (note-search--wiki-link-at-point) "Foo Bar"))
    (goto-char 3)
    (should-not (note-search--wiki-link-at-point))))

(ert-deftest note-search-test-url-and-jira-at-point ()
  (with-temp-buffer
    (insert "a [site](<https://x.org/p>) b https://y.org/q) PROJ-12 c")
    (goto-char 5)
    (should (equal (car (note-search--url-at-point)) "https://x.org/p"))
    (goto-char (point-max))
    (goto-char (+ 3 (search-backward "https://y")))
    (should (equal (car (note-search--url-at-point)) "https://y.org/q"))
    (goto-char (+ 2 (search-forward "PROJ")))
    (should (equal (car (note-search--jira-key-at-point)) "PROJ-12"))))

;;;; @ completion

(ert-deftest note-search-test-at-capf ()
  (let ((note-search--names-cache '("augen" "neo4j-migration")))
    (with-temp-buffer
      (insert "hi @neo")
      (let ((res (note-search-at-capf)))
        (should res)
        (should (equal (buffer-substring (nth 0 res) (nth 1 res)) "neo"))
        ;; Simulate accepting a candidate.
        (delete-region (nth 0 res) (nth 1 res))
        (insert "neo4j-migration")
        (funcall (plist-get (nthcdr 3 res) :exit-function) "neo4j-migration" 'finished)
        (should (equal (buffer-string) "hi [[neo4j-migration]]"))))
    (with-temp-buffer
      (insert "user@host")
      (should-not (note-search-at-capf)))))

(ert-deftest note-search-test-at-later-word ()
  (let ((note-search--names-cache '("alex kleschenkow" "klee" "gabi_haas" "eng-47" "x (y)")))
    (cl-flet ((all (s) (all-completions s #'note-search--at-table)))
      (should (equal (all "kle") '("klee" "kleschenkow (alex kleschenkow)")))
      (should (equal (all "Haas") '("Haas (gabi_haas)")))
      (should (equal (all "47") '("47 (eng-47)")))
      (should-not (all "eschen"))
      (should (equal (all "kleschenkow (alex kleschenkow)") '("kleschenkow (alex kleschenkow)")))
      ;; Styles that match anywhere ask with an empty string: no name twice.
      (should (equal (all "") note-search--names-cache)))
    (should (equal (note-search--alias-name "x (y)") "x (y)"))
    (should (equal (note-search--alias-name "Haas (gabi_haas)") "gabi_haas"))
    (should (equal (note-search--alias-name "Klee") "klee"))
    (with-temp-buffer
      (insert "@kles")
      (let ((res (note-search-at-capf)) (choice "kleschenkow (alex kleschenkow)"))
        (delete-region (nth 0 res) (nth 1 res))
        (insert choice)
        (funcall (plist-get (nthcdr 3 res) :exit-function) choice 'finished)
        (should (equal (buffer-string) "[[alex kleschenkow]]"))))))

(ert-deftest note-search-test-names-of-active-sources ()
  (let ((old (default-toplevel-value 'note-search-sources))
        note-search--names-cache note-search--names-sources)
    (unwind-protect
        (cl-flet ((names (more &rest active)
                    (set-default-toplevel-value 'note-search-sources active)
                    (note-search--names more)))
          (note-search--set-names
           '("/n/Gabi_Haas.md\tperson\t" "/m/main.c\tcode\tc" "/n/code.md\tcode\t"
             "/j/eng-1.md\t\t" "/j/gabi_haas.md\t\t")
           '(("notes" . "/n/") ("jira" . "/j/") ("mono" . "/m/")))
          (should (equal note-search--names-cache '("gabi_haas" "code" "eng-1")))
          (should (equal (names nil) '("gabi_haas" "code" "eng-1")))
          (should (equal (names nil "notes") '("gabi_haas" "code")))
          (should (equal (names nil "jira") '("gabi_haas" "eng-1")))
          (should (equal (names '("jira") "notes") '("gabi_haas" "code" "eng-1")))
          (names nil "notes")
          (should-not (all-completions "eng" #'note-search--at-table))
          (should-not (all-completions "1" #'note-search--at-table))
          ;; Sources chosen for one search are added.
          (let ((note-search-sources '("jira")))
            (should (equal (note-search--names) '("gabi_haas" "code" "eng-1")))))
      (set-default-toplevel-value 'note-search-sources old))))

(ert-deftest note-search-test-tag-capf ()
  (let ((note-search-sources '("notes")) note-search--tags-cache used)
    (cl-letf (((symbol-function 'note-search-tags)
               (lambda () (setq used note-search-sources) '("audi" "Project/TSE"))))
      (dolist (case '(("#au" "audi") ("x (#project/t" "project/tSE") ("type: \"#AU" "AUdi")
                      ("a#au") ("http://x/#au") ("# au") ("## ")))
        (with-temp-buffer
          (insert (car case))
          (let ((res (note-search-tag-capf)))
            (should (equal (and res (all-completions (buffer-substring (nth 0 res) (nth 1 res))
                                                     (nth 2 res)))
                           (cdr case))))))
      (with-temp-buffer
        (insert "#project/tSE")
        (funcall (plist-get (nthcdr 3 (note-search-tag-capf)) :exit-function) "project/tSE" 'finished)
        (should (equal (buffer-string) "#Project/TSE")))
      ;; Tags are those of the active sources, also after these change.
      (should (equal used '("notes")))
      (let ((note-search-sources '("jira")))
        (all-completions "a" #'note-search--active-tags-table)
        (should (equal used '("jira"))))
      (should (equal note-search-sources '("notes")))
      (with-temp-buffer
        (insert "```c\n#au\n```\n")
        (markdown-mode)
        (font-lock-ensure)
        (goto-char 9)
        (should-not (note-search-tag-capf))))))

(ert-deftest note-search-test-query-capf ()
  (let ((note-search--names-cache '("emacs" "project x"))
        (note-search--query-tags '("tool" "tool/emacs")))
    (with-temp-buffer
      (insert "#tool @ema")
      (let ((res (note-search-query-capf)))
        (should (equal (buffer-substring (nth 0 res) (nth 1 res)) "ema"))
        (should (equal (all-completions "ema" (nth 2 res)) '("emacs")))))
    (with-temp-buffer
      (insert "(a OR #to")
      (let ((res (note-search-query-capf)))
        (should (equal (all-completions "to" (nth 2 res)) (quote ("tool" "tool/emacs"))))))
    ;; A name with a space cannot follow @, so it becomes [[name]].
    (with-temp-buffer
      (insert "@pro")
      (let ((res (note-search-query-capf)))
        (delete-region (nth 0 res) (nth 1 res))
        (insert "project x")
        (funcall (plist-get (nthcdr 3 res) :exit-function) "project x" 'finished)
        (should (equal (buffer-string) "[[project x]]"))))
    (with-temp-buffer
      (insert "word a#b")
      (should-not (note-search-query-capf)))))

(ert-deftest note-search-test-attr-value-capf ()
  (let ((note-search--query-values '(("project" "TSE" "[[abis]]" "abis")))
        (note-search--names-cache nil))
    (with-temp-buffer
      (insert "@x [project:ts")
      (let ((res (note-search-query-capf)))
        (should (equal (buffer-substring (nth 0 res) (nth 1 res)) "ts"))
        (should (equal (all-completions "" (nth 2 res)) '("TSE" "abis")))
        (delete-region (nth 0 res) (nth 1 res))
        (insert "TSE")
        (funcall (plist-get (nthcdr 3 res) :exit-function) "TSE" 'finished)
        (should (equal (buffer-string) "@x [project:TSE]"))))
    (with-temp-buffer
      (insert "[project:TSE] word")
      (should-not (note-search--attr-value-capf)))))

(ert-deftest note-search-test-note-key-capf ()
  (let ((note-search--query-values '(("people" "Harald Stürmer" "harald_stürmer.md"))))
    (with-temp-buffer
      (insert "@tse !people:har")
      (let ((res (note-search--note-key-capf)))
        (should (equal (buffer-substring (nth 0 res) (nth 1 res)) "har"))
        (should (equal (nth 2 res) '("harald_stürmer")))))
    (let ((note-search--query-tags '("Project/TSE" "meeting"))
          (note-search--names-cache '("Harald Stürmer" "tse")))
      (with-temp-buffer
        (insert "word #pro")
        (let ((res (note-search--note-key-capf)))
          (should (equal (buffer-substring (nth 0 res) (nth 1 res)) "pro"))
          (should (equal (nth 2 res) '("project/tse" "meeting")))))
      (with-temp-buffer
        (insert "!@har")
        (should (equal (nth 2 (note-search--note-key-capf)) '("harald_stürmer" "tse")))))))

(ert-deftest note-search-test-insert-dispatch-timeout ()
  (with-temp-buffer
    (cl-letf (((symbol-function 'read-event) (lambda (&rest _) nil)))
      (note-search-insert-dispatch)
      (should (equal (buffer-string) "/")))
    (cl-letf (((symbol-function 'read-event) (lambda (&rest _) ?x)))
      (let ((unread-command-events nil))
        (note-search-insert-dispatch)
        (should (equal unread-command-events '(?x)))))))

;;;; Quick capture

(ert-deftest note-search-test-capture-saves-via-cli ()
  (let (sent)
    (cl-letf (((symbol-function 'make-process)
               (lambda (&rest args) (setq sent (plist-get args :command)) nil))
              ((symbol-function 'pop-to-buffer) (lambda (buf &rest _) (set-buffer buf))))
      (note-search-quick-capture)
      (let ((buf (current-buffer)))
        (goto-char (point-max))
        (insert "Idea\nmore")
        (save-buffer)
        (should (equal sent (list note-search-command "create-note" "-t" "daily"
                                  (concat "### Idea\n" (format-time-string "Created: %Y-%m-%d %H:%M")
                                          "\nmore"))))
        (should-not (file-exists-p buffer-file-name))
        (with-current-buffer buf (set-buffer-modified-p nil))
        (kill-buffer buf)))))

(ert-deftest note-search-test-capture-context-line ()
  (let ((note-search-notes-directory temporary-file-directory)
        (time (encode-time '(0 32 14 4 11 2026))))
    (should (equal (note-search--capture-context-line time)
                   "Created: 2026-11-04 14:32"))
    (should (equal (note-search--capture-context-line
                    time (expand-file-name "project/TSE Plan.md" temporary-file-directory) 3)
                   "Created: 2026-11-04 14:32 from [[tse plan]]"))
    (should (equal (note-search--capture-context-line time "/src/a b/main.rs" 42)
                   "Created: 2026-11-04 14:32 from [main.rs:42](</src/a b/main.rs>)"))))

;;;; Inline backlinks

(defconst note-search-test--blocks
  '((:filename "meeting.md" :start_line 6 :end_line 7 :breadcrumb "meeting.md > Intro"
     :text "## Topic   \n\nTalked about [[target]]")
    (:filename "front.md" :start_line 1 :end_line 1 :breadcrumb "front.md" :text "")))

(defmacro note-search-test--with-backlinks (file content &rest body)
  "Visit FILE (in a temp notes dir) holding CONTENT with stubbed backlinks."
  (declare (indent 2))
  `(note-search-test--with-notes
     (let* ((path (expand-file-name ,file dir))
            (note-search-backlinks-inline t))
       (when ,content (note-search-test--write path ,content))
       (cl-letf (((symbol-function 'note-search--backlink-blocks)
                  (lambda (_) note-search-test--blocks)))
         (let ((buf (find-file-noselect path)))
           (unwind-protect
               (with-current-buffer buf
                 (note-search-backlinks-refresh)
                 ,@body)
             (with-current-buffer buf (set-buffer-modified-p nil))
             (kill-buffer buf)))))))

(ert-deftest note-search-test-backlinks-format ()
  (let ((note-search-notes-directory "/n/"))
    (let ((text (note-search--backlinks-format note-search-test--blocks)))
      (should (equal (substring-no-properties text)
                     (concat "─── Linked from 2 sections ───\n\n"
                             "meeting.md › Intro:6\n  ## Topic\n\n  Talked about [[target]]\n"
                             "\nfront.md:1\n")))
      (should (equal (get-text-property (string-search "Talked" text) 'note-search-loc text)
                     '("/n/meeting.md" . 8))))))

(ert-deftest note-search-test-backlinks-not-saved ()
  (note-search-test--with-backlinks "target.md" "# Target\nbody"
    (should (string-search "Linked from 2 sections" (buffer-string)))
    (should-not (buffer-modified-p))
    (should (get-text-property (1- (point-max)) 'read-only))
    (goto-char (point-min))
    (end-of-line 2)
    (insert " more")
    (save-buffer)
    (should (equal (with-temp-buffer (insert-file-contents path) (buffer-string))
                   "# Target\nbody more"))
    (should (string-search "Linked from" (buffer-string)))
    (should-not (buffer-modified-p))))

(ert-deftest note-search-test-backlinks-new-page ()
  (note-search-test--with-backlinks "new page.md" nil
    (should-not (file-exists-p buffer-file-name))
    (should (string-prefix-p "─── Linked from" (buffer-string)))
    (should-not (buffer-modified-p))
    (goto-char (point-min))
    (insert "Hello\n")
    (save-buffer)
    (should (equal (with-temp-buffer (insert-file-contents path) (buffer-string))
                   "Hello\n"))))

(ert-deftest note-search-test-backlinks-visit-and-toggle ()
  (note-search-test--with-backlinks "target.md" "body\n"
    (let (visited)
      (cl-letf (((symbol-function 'note-search--visit) (lambda (loc) (setq visited loc))))
        (goto-char (point-min))
        (search-forward "Talked")
        ;; markdown-mode's font-lock strips `keymap' text properties.
        (remove-text-properties (point-min) (point-max) '(keymap nil))
        (should (eq (key-binding (kbd "RET") nil nil (point)) #'note-search-backlinks-visit))
        (note-search-backlinks-visit))
      (should (equal visited (cons (expand-file-name "meeting.md" dir) 8))))
    (note-search-backlinks-toggle)
    (should (equal (buffer-string) "body\n"))
    (should-not (overlays-in (point-min) (point-max)))
    (should-not (buffer-modified-p))))

;;;; Daily sub-note

(ert-deftest note-search-test-subnote-body ()
  (let ((time (encode-time '(0 7 9 10 12 2026))))
    (should (equal (note-search--subnote-body "My Note [[Other]] #todo" "body of #idea with [[Link]]\n## Sub" time)
                   (concat "### My Note [[Other]] #todo [[Link]] #idea\n[time:: 09:07]\n"
                           "body of #idea with [[Link]]\n## Sub")))
    (should (equal (note-search--subnote-body "  Plain  " "" time) "### Plain\n[time:: 09:07]\n"))
    ;; A # inside a word or link is no tag.
    (should (equal (note-search--subnote-body "T" "C#x [[a#b]]" time)
                   "### T [[a#b]]\n[time:: 09:07]\nC#x [[a#b]]"))))

(ert-deftest note-search-test-daily-subnote-saves-via-cli ()
  (let (sent)
    (cl-letf (((symbol-function 'make-process)
               (lambda (&rest args) (setq sent (plist-get args :command)) nil))
              ((symbol-function 'pop-to-buffer) (lambda (buf &rest _) (set-buffer buf))))
      (note-search-daily-subnote "Standup [[team]]")
      (let ((buf (current-buffer)))
        (insert "Talked about #release")
        (save-buffer)
        (should (equal (butlast sent) (list note-search-command "create-note" "-t" "daily")))
        (should (string-match-p
                 "\\`### Standup \\[\\[team\\]\\] #release\n\\[time:: [0-9:]+\\]\nTalked about #release\\'"
                 (car (last sent))))
        (should-not (file-exists-p buffer-file-name))
        (with-current-buffer buf (set-buffer-modified-p nil))
        (kill-buffer buf)))))

(ert-deftest note-search-test-find-file-opens-documents-elsewhere ()
  (let (external internal)
    (cl-letf (((symbol-function 'call-process)
               (lambda (_program _in _out _display f) (setq external f)))
              ((symbol-function 'find-file) (lambda (f &rest _) (setq internal f))))
      (should-not (note-search--find-file "/x/a.DOCX"))
      (should (equal external "/x/a.DOCX"))
      (should-not internal)
      (should-not (note-search--find-file "/x/a.pdf"))
      (should (equal internal "/x/a.pdf"))
      (should (note-search--find-file "/x/a.md"))
      (should (equal internal "/x/a.md")))))

;;;; Source and type filter

(ert-deftest note-search-test-filter-applies-to-searches-only ()
  (let ((note-search-sources '("notes" "jira"))
        (note-search-result-types '("image")))
    (dolist (command '("notes" "todos" "segments" "search"))
      (should (equal (note-search--filtered (list command "x"))
                     (list command "x" "--source" "notes,jira" "--type" "image"))))
    (should (equal (note-search--filtered '("values" "tag"))
                   '("values" "tag" "--source" "notes,jira")))
    (should (equal (note-search--filtered '("list-names")) '("list-names")))
    (should (equal (note-search--prompt "Note: ") "Note [notes, jira; image]: ")))
  (let (note-search-sources note-search-result-types)
    (should (equal (note-search--filtered '("notes")) '("notes")))
    (should (equal (note-search--prompt "Note: ") "Note: "))))

(ert-deftest note-search-test-select-filter ()
  (let (note-search-sources note-search-result-types offered answer)
    (cl-letf (((symbol-function 'note-search--lines)
               (lambda (&rest args)
                 (if (equal args '("sources"))
                     '("notes\t/n\t3 notes" "jira\t/j\t2 notes")
                   '("Unique values for 'attr:type':" "  image" "  person"))))
              ((symbol-function 'completing-read-multiple)
               (lambda (_prompt values &rest _) (setq offered (all-completions "" values)) answer)))
      (setq answer '("jira"))
      (note-search-select-sources)
      (should (equal offered '("*all*" "notes" "jira")))
      (should (equal note-search-sources '("jira")))
      (setq answer '("image" "person"))
      (note-search-select-types)
      (should (equal note-search-result-types '("image" "person")))
      (setq answer '("*all*"))
      (note-search-select-sources)
      (should-not note-search-sources)
      (setq answer nil)
      (note-search-select-types)
      (should-not note-search-result-types))))

(ert-deftest note-search-test-prefix-asks-for-sources-once ()
  (let ((note-search-sources '("notes")) note-search-result-types calls)
    (cl-letf (((symbol-function 'note-search--read-sources) (lambda () '("jira")))
              ((symbol-function 'note-search--lines)
               (lambda (&rest args)
                 (push (note-search--filtered args) calls)
                 (if (equal (car args) "values") '("Unique values for 'tag':" "  alpha") '("x"))))
              ((symbol-function 'completing-read) (lambda (_p table &rest _) (car table)))
              ((symbol-function 'read-string) (lambda (&rest _) "phrase"))
              ((symbol-function 'note-search--pick) #'ignore))
      (dolist (command '(note-search-search-by-tag note-search-ranked-search
                         note-search-search-today))
        ;; With a prefix everything the command runs uses the chosen source.
        (dolist (arg '((4) 4 1))
          (setq calls nil)
          (let ((current-prefix-arg arg)) (call-interactively command))
          (should calls)
          (dolist (call calls)
            (should (equal (cadr (member "--source" call)) "jira"))))
        ;; The default is unchanged, and used without C-u and from Lisp.
        (should (equal note-search-sources '("notes")))
        (setq calls nil)
        (call-interactively command)
        (should (equal (cadr (member "--source" (car calls))) "notes")))
      (setq calls nil)
      (note-search-ranked-search "x")
      (should (equal (cadr (member "--source" (car calls))) "notes")))))

(ert-deftest note-search-test-prefix-quit-leaves-nothing-behind ()
  (let ((note-search-sources '("notes")) used)
    (cl-letf (((symbol-function 'note-search--read-sources) (lambda () '("jira")))
              ((symbol-function 'read-string) (lambda (&rest _) (signal 'quit nil)))
              ((symbol-function 'note-search--pick) #'ignore)
              ((symbol-function 'note-search--lines)
               (lambda (&rest _) (setq used note-search-sources) '("x"))))
      (let ((current-prefix-arg '(4)))
        (condition-case nil (call-interactively #'note-search-ranked-search) (quit nil)))
      (note-search-ranked-search "x")
      (should (equal used '("notes"))))))

(ert-deftest note-search-test-similar-prefix ()
  (let (sections)
    (cl-letf (((symbol-function 'note-search--read-sources) (lambda () '("jira")))
              ((symbol-function 'note-search--similar-text)
               (lambda (section) (push (list (and section t) note-search-sources) sections) "x"))
              ((symbol-function 'note-search--lines) #'ignore))
      (with-temp-buffer
        (setq buffer-file-name "/n/a.md")
        (let ((note-search-sources '("notes")))
          (pcase-dolist (`(,command . ,arg)
                         '((note-search-similar) (note-search-similar . 4) (note-search-similar 16)
                           (note-search-similar-section) (note-search-similar-section . 4)))
            (let ((current-prefix-arg arg))
              (ignore-errors (call-interactively command)))))
        (setq buffer-file-name nil)))
    (should (equal (nreverse sections)
                   '((nil ("notes")) (nil ("jira")) (nil ("jira"))
                     (t ("notes")) (t ("jira")))))))

(ert-deftest note-search-test-one-time-sources-survive-picker-change ()
  (cl-letf* ((later nil) (seen nil)
             ((symbol-function 'run-at-time) (lambda (_time _repeat f) (setq later f)))
             ((symbol-function 'abort-recursive-edit) #'ignore))
    (let ((note-search-sources '("notes")))
      (let ((note-search-sources '("jira")) (note-search--one-time t))
        (note-search--leave-picker (lambda (x)
                                     (push (list x note-search-sources) seen)
                                     (setq note-search-sources '("other")))
                                   "input"))
      (funcall later)
      (should (equal seen '(("input" ("jira")))))
      ;; Changing the sources in that picker changed only that search.
      (should (equal note-search-sources '("notes")))
      ;; Without a one-time choice the change is lasting.
      (note-search--leave-picker (lambda () (setq note-search-sources '("other"))))
      (funcall later)
      (should (equal note-search-sources '("other"))))))

(ert-deftest note-search-test-filter-keys-in-pickers ()
  (dolist (map (list note-search-list-map note-search-segments-map
                     note-search-note-map note-search-filter-map))
    (should (eq (keymap-lookup map "C-c s") #'note-search-picker-select-sources))
    (should (eq (keymap-lookup map "C-c t") #'note-search-picker-select-types))))

;;; note-search-test.el ends here
