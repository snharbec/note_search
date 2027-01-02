"""The search window: a field, the results and a preview of the selected one.
Searching and opening files is done by `note_search web`."""

import time
import unicodedata
from pathlib import Path

from gi.repository import Adw, Gdk, Gio, GLib, Gtk, Gtk4LayerShell, Pango

from completion import FILE_TIMES, complete, typed_sources
from pictures import COLUMNS, CSS as PICTURE_CSS, picture
from preview import Preview

WIDTH, HEIGHT = 980, 620
SUGGESTION_HEIGHT = 26
# Exists if the results are pictures in columns instead of a list.
IN_PICTURES = Path(GLib.get_user_config_dir()) / "note-search-quick" / "pictures"
# Holds the number of columns.
PICTURE_COLUMNS = IN_PICTURES.with_name("picture-columns")

CSS = """
window.quick-search { background: none; box-shadow: none; }
.quick-search .card {
  background: @window_bg_color; color: @window_fg_color; border-radius: 14px;
  border: 1px solid alpha(@window_fg_color, 0.15); box-shadow: 0 6px 24px alpha(black, 0.35);
}
.quick-search.plain .card { box-shadow: none; }
.quick-search .field { font-size: 24px; font-weight: 300; }
.quick-search .mode { font-size: 15px; }
.quick-search list { background: none; }
.quick-search list > row { padding: 7px 10px; margin-bottom: 2px; border-radius: 7px; background: none; }
.quick-search list > row:selected { background: alpha(@accent_bg_color, 0.22); color: inherit; }
.quick-search .suggestions {
  background: @popover_bg_color; color: @popover_fg_color; border-radius: 8px;
  border: 1px solid alpha(@window_fg_color, 0.15); box-shadow: 0 3px 8px alpha(black, 0.25);
}
.quick-search .suggestions listview { background: none; padding: 4px; }
.quick-search .suggestions listview > row { padding: 0 10px; min-height: 26px; border-radius: 5px; background: none; }
.quick-search .suggestions listview > row:selected { background: alpha(@accent_bg_color, 0.22); color: inherit; }
"""

# Documents and images open in their own program, everything else in Emacs.
DOCUMENTS = ("pdf", "docx", "doc", "xlsx", "xlsm", "xls", "ods", "jpg", "jpeg", "png", "tif", "tiff", "heic",
             "webp", "eml", "emlx", "msg")


def is_document(filename):
    return filename.lower().rpartition(".")[2] in DOCUMENTS


def folded(text):
    """`text` without case and accents, with as many characters."""
    return "".join((unicodedata.normalize("NFD", c)[0].lower() or c)[0] for c in text)


def marked(text, query, color):
    """`text` as markup with the typed words in bold; filters are no words."""
    text = unicodedata.normalize("NFC", text)
    plain = folded(text)
    bold = [False] * len(text)
    for word in unicodedata.normalize("NFC", query).split():
        if len(word) < 2 or any(c in "#@:[" for c in word):
            continue
        word = folded(word)
        found = plain.find(word)
        while found >= 0:
            bold[found:found + len(word)] = [True] * len(word)
            found = plain.find(word, found + len(word))
    result, start = "", 0
    for end in range(1, len(text) + 1):
        if end == len(text) or bold[end] != bold[start]:
            part = GLib.markup_escape_text(text[start:end])
            result += f'<span weight="bold" color="{color}">{part}</span>' if bold[start] else part
            start = end
    return result


def saved_columns():
    try:
        columns = int(PICTURE_COLUMNS.read_text())
    except (OSError, ValueError):
        return 3
    return columns if columns in COLUMNS else 3


def label(text="", *classes, **properties):
    return Gtk.Label(label=text, css_classes=list(classes), xalign=0, **properties)


class SearchWindow(Gtk.ApplicationWindow):
    def __init__(self, app, server, edit_sources):
        super().__init__(application=app, title="Note Search", css_classes=["quick-search"], decorated=False)
        self._server = server
        self._edit_sources = edit_sources
        self._matches = []
        self._selected = 0
        self._message = None
        self._in_names = False
        self._in_pictures = IN_PICTURES.exists()
        self._columns = saved_columns()
        self._loading = Gio.Cancellable()  # cancels loading the pictures
        self._timer = 0
        self._searching = None  # cancels the running search
        self._after_search = None
        # Completions of the filter at the cursor, and the chosen one. There is
        # none while the typed text may just be a word.
        self._suggestions = []
        self._suggested = None
        self._completion = None
        # Whether what is typed is one of the suggestions.
        self._typed_out = False
        self._names = {}
        self._names_load = 0
        self._composing = False

        self._preview = Preview(server, self.dismiss)
        self._build()
        keys = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        keys.connect("key-pressed", self._on_key)
        self.add_controller(keys)
        self.connect("notify::is-active", self._on_active)
        self._update_results()

    # Window

    def _build(self):
        provider = Gtk.CssProvider()
        provider.load_from_string(CSS + PICTURE_CSS)
        Gtk.StyleContext.add_provider_for_display(
            Gdk.Display.get_default(), provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

        self._field = Gtk.Text(css_classes=["field"], hexpand=True)
        self._changed = self._field.connect("changed", self._on_changed)
        self._field.connect("preedit-changed", lambda _, text: setattr(self, "_composing", bool(text)))
        self._spinner = Gtk.Spinner()
        self._mode = label("", "mode", "dim-label")
        sources = Gtk.Button(icon_name="emblem-system-symbolic", tooltip_text="Data sources (Ctrl+,)",
                             valign=Gtk.Align.CENTER, can_focus=False, css_classes=["flat"])
        sources.connect("clicked", lambda _: self._edit_sources())
        top = Gtk.Box(spacing=12, margin_start=18, margin_end=18, height_request=62)
        self._view = Gtk.Button(valign=Gtk.Align.CENTER, can_focus=False, css_classes=["flat"])
        self._view.connect("clicked", lambda _: self._toggle_pictures())
        for child in (Gtk.Image(icon_name="system-search-symbolic", pixel_size=22, css_classes=["dim-label"]),
                      self._field, self._spinner, self._mode, self._view, sources):
            top.append(child)

        self._list = Gtk.ListBox(can_focus=False, margin_top=8, margin_bottom=8, margin_start=8, margin_end=8)
        self._grid = Gtk.FlowBox(can_focus=False, margin_top=8, margin_bottom=8, margin_start=8, margin_end=8,
                                 homogeneous=True, row_spacing=2, column_spacing=2)
        self._empty = label("", "dim-label", margin_top=40, wrap=True, justify=Gtk.Justification.CENTER)
        self._empty.set_xalign(0.5)
        content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        content.append(self._empty)
        content.append(self._list)
        content.append(self._grid)
        self._show_columns()
        self._results = Gtk.ScrolledWindow(child=content, width_request=430, can_focus=False,
                                           hscrollbar_policy=Gtk.PolicyType.NEVER)
        middle = Gtk.Box(vexpand=True)
        for child in (self._results, Gtk.Separator(), self._preview.web):
            middle.append(child)

        self._error = label("", "error", "caption", hexpand=True, ellipsize=Pango.EllipsizeMode.END)
        self._tab_hint = label("", "caption", "dim-label")
        # To the right is larger.
        self._size = Gtk.Scale(adjustment=Gtk.Adjustment(lower=COLUMNS[0], upper=COLUMNS[-1], step_increment=1),
                               round_digits=0, width_request=100, can_focus=False, valign=Gtk.Align.CENTER,
                               tooltip_text="Size of the pictures (Ctrl++ Ctrl+−)")
        self._size.set_value(COLUMNS[0] + COLUMNS[-1] - self._columns)
        self._size.connect("value-changed", lambda size: self._resize(
            COLUMNS[0] + COLUMNS[-1] - round(size.get_value())))
        bottom = Gtk.Box(spacing=18, margin_start=18, margin_end=18, height_request=30)
        for child in (self._error, self._size, label("↩ Open", "caption", "dim-label"),
                      label("Ctrl+↩ Show in folder", "caption", "dim-label"), self._tab_hint):
            bottom.append(child)

        column = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        for child in (top, Gtk.Separator(), middle, Gtk.Separator(), bottom):
            column.append(child)
        self._card = Gtk.Overlay(child=column, css_classes=["card"], overflow=Gtk.Overflow.HIDDEN,
                                 width_request=WIDTH, height_request=HEIGHT)
        self._card.add_overlay(self._build_suggestions())

        if Gtk4LayerShell.is_supported():
            # Covers the screen, so that a click next to the card closes it.
            Gtk4LayerShell.init_for_window(self)
            Gtk4LayerShell.set_namespace(self, "note-search")
            Gtk4LayerShell.set_layer(self, Gtk4LayerShell.Layer.OVERLAY)
            Gtk4LayerShell.set_keyboard_mode(self, Gtk4LayerShell.KeyboardMode.EXCLUSIVE)
            for edge in (Gtk4LayerShell.Edge.TOP, Gtk4LayerShell.Edge.BOTTOM,
                         Gtk4LayerShell.Edge.LEFT, Gtk4LayerShell.Edge.RIGHT):
                Gtk4LayerShell.set_anchor(self, edge, True)
            self._card.set_halign(Gtk.Align.CENTER)
            self._card.set_valign(Gtk.Align.CENTER)
            click = Gtk.GestureClick()
            click.connect("pressed", self._on_click)
            self.add_controller(click)
        else:
            self.add_css_class("plain")
            self.set_resizable(False)
        self.set_child(self._card)
        self._update_mode()

    def _build_suggestions(self):
        def setup(_, item):
            row = Gtk.Box(spacing=8)
            row.append(label(hexpand=True, ellipsize=Pango.EllipsizeMode.END))
            row.append(label("", "dim-label"))
            click = Gtk.GestureClick()
            click.connect("released", lambda *_: self._accept(item.get_position()))
            row.add_controller(click)
            item.set_child(row)

        def bind(_, item):
            suggestion = self._suggestions[item.get_position()]
            name = item.get_child().get_first_child()
            name.set_label(suggestion.label)
            name.get_next_sibling().set_label(suggestion.detail)

        factory = Gtk.SignalListItemFactory()
        factory.connect("setup", setup)
        factory.connect("bind", bind)
        self._choice = Gtk.SingleSelection(autoselect=False, can_unselect=True)
        self._suggestion_list = Gtk.ListView(model=self._choice, factory=factory, can_focus=False)
        self._suggestion_box = Gtk.ScrolledWindow(
            child=self._suggestion_list, css_classes=["suggestions"], visible=False, overflow=Gtk.Overflow.HIDDEN,
            hscrollbar_policy=Gtk.PolicyType.NEVER, halign=Gtk.Align.START, valign=Gtk.Align.START,
            margin_start=46, margin_top=58, width_request=380)
        return self._suggestion_box

    def show_search(self):
        if Gtk4LayerShell.is_layer_window(self):
            # A little above the middle, if the smallest screen has room for it.
            height = min(m.get_geometry().height for m in Gdk.Display.get_default().get_monitors())
            self._card.set_margin_bottom(int(max(0, min(height * 0.16, height - HEIGHT - 60))))
        self._load_names()
        self._preview.load()
        self.present()
        # Typing replaces the last search.
        self._field.grab_focus()
        self._field.select_region(0, -1)

    def dismiss(self):
        self.set_visible(False)

    def _on_active(self, *_):
        # A new keyboard or input method takes the focus only for a moment.
        if not self.is_active():
            GLib.timeout_add(100, lambda: None if self.is_active() else self.dismiss())

    def toggle(self):
        self.dismiss() if self.is_visible() else self.show_search()

    def _on_click(self, _gesture, _presses, x, y):
        _, area = self._card.compute_bounds(self)
        inside = (area.get_x() <= x <= area.get_x() + area.get_width()
                  and area.get_y() <= y <= area.get_y() + area.get_height())
        if not inside:
            self.dismiss()

    def _on_key(self, _controller, key, _code, state):
        # Return, Escape and the arrows belong to an input method while it composes.
        if self._composing:
            return False
        control = state & Gdk.ModifierType.CONTROL_MASK
        step = {Gdk.KEY_Down: 1, Gdk.KEY_KP_Down: 1, Gdk.KEY_Up: -1, Gdk.KEY_KP_Up: -1}.get(key)
        if key == Gdk.KEY_Escape:
            self._close_suggestions() if self._suggestions else self.dismiss()
        elif step:
            self._move_suggestion(step) if self._suggestions else self._move_row(step)
        elif (key in (Gdk.KEY_Left, Gdk.KEY_Right) and self._in_pictures and self._matches and not self._suggestions
              and not state & Gtk.accelerator_get_default_mod_mask()):
            self._select(self._selected + (1 if key == Gdk.KEY_Right else -1))
        elif key == Gdk.KEY_Tab:
            if not self._tab():
                self.error_bell()
        elif key in (Gdk.KEY_Return, Gdk.KEY_KP_Enter):
            self._open(reveal=True) if control else self._enter()
        elif key == Gdk.KEY_Left and state & Gdk.ModifierType.ALT_MASK and self._preview.followed:
            self._preview.go_back()
        elif key == Gdk.KEY_comma and control:
            self._edit_sources()
        elif key == Gdk.KEY_p and control:
            self._toggle_pictures()
        elif key in (Gdk.KEY_plus, Gdk.KEY_equal, Gdk.KEY_KP_Add) and control and self._in_pictures:
            self._size.set_value(self._size.get_value() + 1)
        elif key in (Gdk.KEY_minus, Gdk.KEY_KP_Subtract) and control and self._in_pictures:
            self._size.set_value(self._size.get_value() - 1)
        else:
            return False
        return True

    # Search

    def _on_changed(self, _field):
        self._search()
        # GTK moves the cursor after this signal. Before the next key, though.
        GLib.idle_add(self._suggest, priority=GLib.PRIORITY_HIGH)

    def _search(self):
        if self._timer:
            GLib.source_remove(self._timer)
            self._timer = 0
        if self._searching:
            self._searching.cancel()
            self._searching = None
        self._after_search = None
        query = self._field.get_text().strip()
        if not query:
            return self._show([], None)
        self._spinner.start()
        cancellable = self._searching = Gio.Cancellable()

        def send():
            self._timer = 0
            self._server.get("api/find", done, cancellable, q=query, mode="files" if self._in_names else "content")
            return GLib.SOURCE_REMOVE

        def done(answer, error):
            if cancellable.is_cancelled():
                return
            self._searching = None
            matches = answer["matches"] if answer else []
            self._show(matches, error or (None if matches else "Nothing found"))
            if after := self._after_search:
                self._after_search = None
                after()

        # Wait for the next key.
        self._timer = GLib.timeout_add(150, send)

    def _show(self, matches, message):
        self._spinner.stop()
        self._matches = matches
        self._message = message
        self._update_results()
        self._select(0)

    def _select(self, index):
        self._selected = max(0, min(index, len(self._matches) - 1))
        row = None
        if self._matches and self._in_pictures:
            row = self._grid.get_child_at_index(self._selected)
            self._grid.select_child(row)
        elif self._matches:
            row = self._list.get_row_at_index(self._selected)
            self._list.select_row(row)
        if row and self._selected:
            self._results.get_child().scroll_to(row, None)
        else:
            self._results.get_vadjustment().set_value(0)
        self._preview.show(self._matches[self._selected] if row else None, self._field.get_text())

    def _move_row(self, step):
        columns = self._columns if self._in_pictures else 1
        selected = self._selected + step * columns
        # The last row may be shorter.
        if 0 <= selected and selected // columns <= (len(self._matches) - 1) // columns:
            self._select(selected)

    def _toggle_pictures(self):
        self._in_pictures = not self._in_pictures
        if self._in_pictures:
            IN_PICTURES.parent.mkdir(parents=True, exist_ok=True)
            IN_PICTURES.touch()
        else:
            IN_PICTURES.unlink(missing_ok=True)
        self._update_mode()
        self._update_results()
        self._select(self._selected)

    def _resize(self, columns):
        if columns == self._columns:
            return
        self._columns = columns
        PICTURE_COLUMNS.parent.mkdir(parents=True, exist_ok=True)
        PICTURE_COLUMNS.write_text(str(columns))
        self._show_columns()
        self._update_results()
        self._select(self._selected)

    def _show_columns(self):
        self._grid.set_css_classes([f"columns-{self._columns}"])
        # The smaller number first: it may not be above the other one.
        self._grid.set_min_children_per_line(1)
        self._grid.set_max_children_per_line(self._columns)
        self._grid.set_min_children_per_line(self._columns)

    def _open(self, reveal=False):
        if self._searching:
            # Not a result of the previous search.
            self._after_search = lambda: self._open(reveal)
            return
        if not self._matches:
            return
        match, line = self._matches[self._selected], 1
        filename = self._preview.followed or match["filename"]
        if not self._preview.followed and match["hits"]:
            line = match["hits"][0]["line"]

        def done(_, error):
            if error:
                self._message = error
                self._update_message()
            else:
                self.dismiss()

        action = "reveal" if reveal else "open" if is_document(filename) else "edit"
        self._server.ask(action, filename, line, done)

    def _update_message(self):
        self._empty.set_visible(not self._matches)
        self._empty.set_label(self._message or "Words, #tag, @note, in:jira, modified:<7d")
        self._error.set_label(self._message or "" if self._matches else "")

    def _update_results(self):
        self._update_message()
        self._list.remove_all()
        self._grid.remove_all()
        self._loading.cancel()
        self._loading = Gio.Cancellable()
        self._list.set_visible(not self._in_pictures)
        self._grid.set_visible(self._in_pictures)
        if self._in_pictures:
            for index, match in enumerate(self._matches):
                child = Gtk.FlowBoxChild(child=picture(match, self._server, self._loading, self._columns))
                child.add_controller(self._click(index))
                self._grid.append(child)
            return
        style = Adw.StyleManager.get_default()
        color = Adw.AccentColor.to_standalone_rgba(style.get_accent_color(), style.get_dark())
        color = "#%02x%02x%02x" % tuple(round(c * 255) for c in (color.red, color.green, color.blue))
        for index, match in enumerate(self._matches):
            self._list.append(self._row(index, match, color))

    def _row(self, index, match, color):
        query = self._field.get_text()
        text = GLib.markup_escape_text(match["filename"])
        if match["hits"]:
            hit = match["hits"][0]
            content = "\n".join(l["text"] for l in hit.get("lines", [])) or hit["text"]
            text = marked(" ".join(content.split()), query, color)
        title = label("", hexpand=True, ellipsize=Pango.EllipsizeMode.END)
        title.set_markup(f'<span weight="500">{marked(match["title"], query, color)}</span>')
        updated = match["updated"]
        first = Gtk.Box(spacing=8)
        first.append(title)
        first.append(label(time.strftime("%x", time.localtime(updated)) if updated else "", "caption", "dim-label"))
        second = label("", "dim-label", ellipsize=Pango.EllipsizeMode.END)
        second.set_markup(f"<small>{text}</small>")
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3)
        box.append(first)
        box.append(second)
        row = Gtk.ListBoxRow(child=box)
        row.add_controller(self._click(index))
        return row

    def _click(self, index):
        def pressed(_gesture, presses, _x, _y):
            if presses == 1:
                self._select(index)
            elif presses == 2:
                self._open()

        click = Gtk.GestureClick()
        click.connect("pressed", pressed)
        return click

    def _update_mode(self):
        self._field.set_placeholder_text("Search file names" if self._in_names else "Search notes")
        self._mode.set_label("Names" if self._in_names else "Content")
        self._size.set_visible(self._in_pictures)
        self._view.set_icon_name("view-list-symbolic" if self._in_pictures else "view-grid-symbolic")
        self._view.set_tooltip_text("List (Ctrl+P)" if self._in_pictures else "Pictures (Ctrl+P)")
        self._tab_hint.set_label("⇥ Complete" if self._suggestions else "⇥ Content or names")

    # Completion

    def _load_names(self):
        """Reads the names to complete again."""
        self._names = {}
        self._names_load += 1
        load, found = self._names_load, {}

        def read(key, path, values):
            def done(answer, _error):
                found[key] = values(answer) if answer else []
                if len(found) == 4 and load == self._names_load:
                    found[":"] = FILE_TIMES + [name for name in found[":"] if name not in FILE_TIMES]
                    self._names.update(found)
                    self._suggest()
            self._server.get(path, done)

        for key, name in (("#", "tags"), ("@", "links"), (":", "attributes")):
            read(key, f"api/{name}", lambda answer: answer["values"])
        read("in", "api/sources", lambda answer: [source["name"] for source in answer["sources"]])

    def _suggest(self):
        completion = self._completion = complete(
            self._field.get_text(), self._field.get_position(), self._names.get(":", []))
        if not completion:
            self._typed_out = False
            return self._close_suggestions()
        # Mail, for example, is only searched with `in:`.
        sources = typed_sources(self._field.get_text())
        key = {"tag": "#", "note": "@", "source": "in", "name": ":"}.get(
            completion.kind, f"{completion.name}:{sources}")
        if completion.kind == "value" and key not in self._names and completion.name not in FILE_TIMES:
            self._close_suggestions()
            names = self._names
            names[key] = []

            def done(answer, _error):
                names[key] = answer["values"] if answer else []
                self._suggest()

            return self._server.get("api/attribute-values", done, key=completion.name,
                                    **({"sources": sources} if sources else {}))
        found = completion.suggestions(self._names.get(key, []))
        typed = completion.typed.lower()
        self._typed_out = any(
            (s.label if completion.kind == "note" else s.text).lower() == typed for s in found)
        if self._typed_out and len(found) == 1:
            found = []
        self._show_suggestions(found, 0 if found and completion.sure else None)

    def _show_suggestions(self, suggestions, suggested):
        self._suggestions = suggestions
        self._choice.set_model(Gtk.StringList.new([s.label for s in suggestions]))
        self._suggestion_box.set_size_request(380, min(len(suggestions), 9) * SUGGESTION_HEIGHT + 10)
        self._suggestion_box.set_visible(bool(suggestions))
        self._choose(suggested)
        self._update_mode()

    def _close_suggestions(self):
        if self._suggestions:
            self._show_suggestions([], None)

    def _choose(self, index):
        self._suggested = index
        if index is None:
            self._choice.set_selected(Gtk.INVALID_LIST_POSITION)
        else:
            self._suggestion_list.scroll_to(index, Gtk.ListScrollFlags.SELECT, None)

    def _move_suggestion(self, step):
        count = len(self._suggestions)
        if self._suggested is None:
            self._choose(0 if step > 0 else count - 1)
        else:
            self._choose((self._suggested + step) % count)

    def _accept(self, index):
        completion, text = self._completion, self._suggestions[index].text
        # [[note]] replaces the @ too.
        start = completion.start - (completion.kind == "note")
        query = self._field.get_text()
        rest = query[completion.end:]
        # The values of an attribute are offered next.
        is_name = completion.kind == "name"
        if not is_name and not rest.startswith(" "):
            text += " "
        with self._field.handler_block(self._changed):
            self._field.set_text(query[:start] + text + rest)
        self._field.set_position(start + len(text))
        self._search()
        self._suggest()
        if not is_name:
            self._close_suggestions()

    def _tab(self):
        """Tab completes a filter, otherwise it switches what is searched. False
        if there is nothing to complete the filter with."""
        if not self._suggestions:
            self._suggest()
        if self._suggestions:
            self._accept(self._suggested or 0)
        elif self._completion and not self._typed_out:
            return False
        else:
            self._in_names = not self._in_names
            self._update_mode()
            self._search()
        return True

    def _enter(self):
        """Return takes a suggestion, unless it is typed already."""
        if self._suggested is not None and not self._typed_out:
            return self._accept(self._suggested)
        self._close_suggestions()
        self._open()
