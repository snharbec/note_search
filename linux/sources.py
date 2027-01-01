"""The window with the data sources: lists them and adds new ones."""

from gi.repository import Adw, Gio, GLib, Gtk


class SourcesWindow(Adw.ApplicationWindow):
    def __init__(self, app, server):
        super().__init__(application=app, title="Data Sources", default_width=560, default_height=520)
        self._server = server
        self._timer = 0
        self._rows = []

        self._list = Adw.PreferencesGroup()
        self._name = Adw.EntryRow(title="Name")
        self._dir = Adw.EntryRow(title="Directory")
        choose = Gtk.Button(icon_name="folder-open-symbolic", tooltip_text="Choose a directory",
                            valign=Gtk.Align.CENTER, css_classes=["flat"])
        choose.connect("clicked", self._choose)
        self._dir.add_suffix(choose)
        self._add = Gtk.Button(label="Add", valign=Gtk.Align.CENTER, css_classes=["suggested-action"])
        self._add.connect("clicked", lambda _: self._save())
        self._form = Adw.PreferencesGroup(title="Add a Data Source", header_suffix=self._add, visible=False)
        for row in (self._name, self._dir):
            row.connect("changed", lambda _: self._update_add())
            row.connect("entry-activated", lambda _: self._save())
            self._form.add(row)
        self._message = Gtk.Label(wrap=True, xalign=0, visible=False, css_classes=["error"])

        page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=24,
                       margin_top=12, margin_bottom=24, margin_start=12, margin_end=12)
        for child in (self._list, self._form, self._message):
            page.append(child)
        view = Adw.ToolbarView(content=Gtk.ScrolledWindow(
            child=Adw.Clamp(child=page), hscrollbar_policy=Gtk.PolicyType.NEVER))
        view.add_top_bar(Adw.HeaderBar())
        self.set_content(view)

        keys = Gtk.ShortcutController()
        keys.add_shortcut(Gtk.Shortcut.new(Gtk.ShortcutTrigger.parse_string("Escape"),
                                           Gtk.NamedAction.new("window.close")))
        self.add_controller(keys)
        self.connect("close-request", self._on_close)
        self._update_add()
        self._load()

    def _on_close(self, _):
        self._stop_timer()
        return False

    def _stop_timer(self):
        if self._timer:
            GLib.source_remove(self._timer)
            self._timer = 0

    def _load(self):
        self._stop_timer()
        self._server.get("api/sources", self._show)
        return GLib.SOURCE_REMOVE

    def _show(self, answer, error):
        if error:
            return self._say(error)
        for row in self._rows:
            self._list.remove(row)
        self._rows = [self._row(source) for source in answer["sources"]]
        for row in self._rows:
            self._list.add(row)
        if answer["can_edit"] and not self._form.get_visible():
            self._form.set_visible(True)
            self._name.grab_focus()
        if not answer["can_edit"]:
            self._say("Data sources can only be added on the computer the server runs on.")
        # Follow a running import, until the window is closed.
        self._stop_timer()
        if self.is_visible() and any((s["status"] or "").startswith("Importing") for s in answer["sources"]):
            self._timer = GLib.timeout_add_seconds(2, self._reload)

    def _reload(self):
        self._timer = 0
        return self._load()

    def _row(self, source):
        count = source["count"]
        row = Adw.ActionRow(title=source["name"], subtitle=source["dir"] or "not in the config file",
                            use_markup=False)
        state = Gtk.Label(label=f"{count:n} {'file' if count == 1 else 'files'}", css_classes=["dim-label"])
        if source["status"]:
            # May be a long error.
            state.set_label(source["status"])
            state.set_properties(wrap=len(source["status"]) > 28, max_width_chars=28)
        row.add_suffix(state)
        return row

    def _say(self, text):
        self._message.set_label(text)
        self._message.set_visible(bool(text))

    def _entered(self):
        return self._name.get_text().strip(), self._dir.get_text().strip()

    def _update_add(self):
        self._add.set_sensitive(all(self._entered()))

    def _choose(self, _):
        def chosen(dialog, result):
            try:
                self._dir.set_text(dialog.select_folder_finish(result).get_path() or "")
            except GLib.Error as error:
                if not error.matches(Gtk.dialog_error_quark(), Gtk.DialogError.DISMISSED):
                    self._say(error.message)

        home = Gio.File.new_for_path(GLib.get_home_dir())
        Gtk.FileDialog(title="Choose a Directory", initial_folder=home).select_folder(self, None, chosen)

    def _save(self):
        name, directory = self._entered()
        if not self._add.get_sensitive():
            return
        self._add.set_sensitive(False)
        self._say("")

        def saved(_, error):
            if error:
                self._update_add()
                return self._say(error)
            self._name.set_text("")
            self._dir.set_text("")
            self._load()

        def listed(answer, error):
            if error:
                return saved(None, error)
            # The server replaces all sources by those it is sent.
            keep = [{key: s[key] for key in ("name", "dir", "code", "mail")} for s in answer["sources"] if s["editable"]]
            self._server.put("api/sources", keep + [{"name": name, "dir": directory}], saved)

        # Another program may have changed them since they were shown.
        self._server.get("api/sources", listed)
