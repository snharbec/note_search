"""Shows the selected file with the preview of the web page: notes formatted,
documents with their first page, and the typed words marked."""

import json
from urllib.parse import urlsplit

from gi.repository import Gdk, Gio, GLib, WebKit


class Preview:
    def __init__(self, server, leave):
        """`leave` is called when a link opens in the browser."""
        self._page = server.address("", embedded="")
        self._leave = leave
        # The file that a link in the preview led to, if that is shown.
        self.followed = None
        self._loaded = self._failed = False
        self._wanted = (None, "")
        self.web = WebKit.WebView(network_session=WebKit.NetworkSession.new_ephemeral(), hexpand=True)
        # The window's background shows through.
        self.web.set_background_color(Gdk.RGBA(0, 0, 0, 0))
        content = self.web.get_user_content_manager()
        content.connect("script-message-received::followed", self._on_followed)
        content.register_script_message_handler("followed")
        self.web.connect("load-changed", self._on_load_changed)
        self.web.connect("load-failed", self._on_load_failed)
        self.web.connect("web-process-terminated", self._on_terminated)
        self.web.connect("decide-policy", self._on_decide_policy)
        self.load()

    def load(self):
        """Does nothing if the page is there already."""
        if not self._loaded and not self.web.is_loading():
            self._failed = False
            self.web.load_uri(self._page)

    def show(self, match, query):
        self._wanted = (match, query)
        self.followed = None
        if not self._loaded:
            return
        file = section = None
        if match:
            file = {"filename": match["filename"], "title": match["title"], "hits": []}
            # Documents start with their first page.
            if match["hits"] and not match["preview"]:
                hit = match["hits"][0]
                section = {"line": hit["line"], "heading": hit["heading"] or ""}
        arguments = GLib.Variant("a{sv}", {"json": GLib.Variant("s", json.dumps([file, query, section]))})
        self._run("await showFile(...JSON.parse(json))", arguments)

    def go_back(self):
        self._run("await goBack()", None)

    def _run(self, script, arguments):
        self.web.call_async_javascript_function(script, -1, arguments, None, None, None, None)

    def _on_followed(self, _content, value):
        self.followed = value.to_string() if value.is_string() else None

    def _on_load_changed(self, _web, event):
        # Also comes after a failure.
        if event == WebKit.LoadEvent.FINISHED and not self._failed:
            self._loaded = True
            self.show(*self._wanted)

    def _on_load_failed(self, *_):
        self._failed = True
        return True  # no error page; the search shows what is wrong

    def _on_terminated(self, *_):
        self._loaded = False
        self.load()

    def _on_decide_policy(self, _web, decision, kind):
        """Web links open in the browser. The page itself shows other notes."""
        if kind == WebKit.PolicyDecisionType.RESPONSE:
            return False
        action = decision.get_navigation_action()
        if action.get_navigation_type() != WebKit.NavigationType.LINK_CLICKED:
            return False
        address = action.get_request().get_uri()
        url = urlsplit(address)
        if url.scheme in ("http", "https", "mailto") and url.hostname != urlsplit(self._page).hostname:
            Gio.AppInfo.launch_default_for_uri_async(address, None, None, None)
            self._leave()
        decision.ignore()
        return True
