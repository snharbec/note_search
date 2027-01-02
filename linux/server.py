"""The JSON API of `note_search web`."""

import json
from urllib.parse import urlencode

from gi.repository import Gio, GLib, Soup


class Server:
    def __init__(self, url):
        self.url = url.rstrip("/")
        self._session = Soup.Session(timeout=20, max_conns_per_host=8)
        # Searches don't wait for pictures; the first pages of Office files take a while.
        self._pictures = Soup.Session(timeout=60, max_conns_per_host=4)

    def address(self, path, **query):
        return f"{self.url}/{path}" + (f"?{urlencode(query)}" if query else "")

    def get(self, path, done, cancellable=None, **query):
        """Calls `done(answer, error)`; one of them is None. Not if cancelled."""
        self._send(Soup.Message.new("GET", self.address(path, **query)), done, cancellable)

    def picture(self, filename, done, cancellable):
        """Calls `done(data)` with the first page of a file, or None. Not if cancelled."""
        message = Soup.Message.new("GET", self.address("api/preview", filename=filename))

        def finish(session, result):
            try:
                data = session.send_and_read_finish(result)
            except GLib.Error:
                data = None
            if not cancellable.is_cancelled():
                done(data if message.props.status_code == 200 else None)

        self._pictures.send_and_read_async(message, GLib.PRIORITY_LOW, cancellable, finish)

    def ask(self, action, filename, line, done):
        """`action` is open, edit or reveal."""
        self._send_json("POST", f"api/{action}", {"filename": filename, "line": line}, done)

    def put(self, path, content, done):
        self._send_json("PUT", path, content, done)

    def _send_json(self, method, path, content, done):
        message = Soup.Message.new(method, self.address(path))
        message.set_request_body_from_bytes("application/json", GLib.Bytes.new(json.dumps(content).encode()))
        self._send(message, done, None)

    def _send(self, message, done, cancellable):
        def finish(session, result):
            try:
                data = session.send_and_read_finish(result).get_data() or b""
                if not 200 <= message.props.status_code < 300:
                    text = data[:300].decode(errors="replace") or message.props.reason_phrase
                    return done(None, text)
                answer = json.loads(data) if data else {}
            except GLib.Error as error:
                if cancellable and cancellable.is_cancelled():
                    return None
                refused = error.matches(Gio.io_error_quark(), Gio.IOErrorEnum.CONNECTION_REFUSED)
                return done(None, f"note_search is not running at {self.url}" if refused else error.message)
            except ValueError:
                return done(None, f"{self.url} is not note_search")
            return done(answer, None)

        self._session.send_and_read_async(message, GLib.PRIORITY_DEFAULT, cancellable, finish)
