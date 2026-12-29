"""The icon in the bar with its menu. GTK 4 has none, so this speaks the D-Bus
protocols StatusNotifierItem and com.canonical.dbusmenu."""

import os

from gi.repository import Gio, GLib

WATCHER = "org.kde.StatusNotifierWatcher"
ITEM_PATH = "/StatusNotifierItem"
MENU_PATH = "/MenuBar"

INTERFACES = Gio.DBusNodeInfo.new_for_xml("""
<node>
  <interface name="org.kde.StatusNotifierItem">
    <property name="Category" type="s" access="read"/>
    <property name="Id" type="s" access="read"/>
    <property name="Title" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="IconName" type="s" access="read"/>
    <property name="ItemIsMenu" type="b" access="read"/>
    <property name="Menu" type="o" access="read"/>
    <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
    <method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
    <method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
    <method name="Scroll"><arg type="i" direction="in"/><arg type="s" direction="in"/></method>
  </interface>
  <interface name="com.canonical.dbusmenu">
    <property name="Version" type="u" access="read"/>
    <property name="TextDirection" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="IconThemePath" type="as" access="read"/>
    <method name="GetLayout">
      <arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/>
      <arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/>
    </method>
    <method name="GetGroupProperties">
      <arg type="ai" direction="in"/><arg type="as" direction="in"/>
      <arg type="a(ia{sv})" direction="out"/>
    </method>
    <method name="GetProperty">
      <arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/>
    </method>
    <method name="Event">
      <arg type="i" direction="in"/><arg type="s" direction="in"/>
      <arg type="v" direction="in"/><arg type="u" direction="in"/>
    </method>
    <method name="EventGroup">
      <arg type="a(isvu)" direction="in"/><arg type="ai" direction="out"/>
    </method>
    <method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
    <method name="AboutToShowGroup">
      <arg type="ai" direction="in"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/>
    </method>
    <signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
  </interface>
</node>""")


class Tray:
    """`entries` are (label, action, is_on); a label of None is a separator and
    `is_on` the state of a check mark, or None."""

    def __init__(self, title, icon, activate, entries):
        self._activate = activate
        self._entries = entries
        self._revision = 1
        self._item = {
            "Category": GLib.Variant("s", "ApplicationStatus"),
            "Id": GLib.Variant("s", "note-search-quick"),
            "Title": GLib.Variant("s", title),
            "Status": GLib.Variant("s", "Active"),
            "IconName": GLib.Variant("s", icon),
            "ItemIsMenu": GLib.Variant("b", False),
            "Menu": GLib.Variant("o", MENU_PATH),
        }
        self._menu = {
            "Version": GLib.Variant("u", 3),
            "TextDirection": GLib.Variant("s", "ltr"),
            "Status": GLib.Variant("s", "normal"),
            "IconThemePath": GLib.Variant("as", []),
        }
        self._bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        item, menu = INTERFACES.interfaces
        self._bus.register_object(ITEM_PATH, item, self._on_item_call, lambda *a: self._item[a[4]], None)
        self._bus.register_object(MENU_PATH, menu, self._on_menu_call, lambda *a: self._menu[a[4]], None)
        self._name = f"org.kde.StatusNotifierItem-{os.getpid()}-1"
        Gio.bus_own_name_on_connection(self._bus, self._name, Gio.BusNameOwnerFlags.NONE, None, None)
        # Also when the bar starts later or again.
        Gio.bus_watch_name_on_connection(self._bus, WATCHER, Gio.BusNameWatcherFlags.NONE, self._register, None)

    def _register(self, *_):
        self._bus.call(WATCHER, "/StatusNotifierWatcher", WATCHER, "RegisterStatusNotifierItem",
                       GLib.Variant("(s)", (self._name,)), None, Gio.DBusCallFlags.NONE, -1, None, None)

    def _on_item_call(self, _bus, _sender, _path, _interface, method, _arguments, call):
        call.return_value(None)
        if method == "Activate":
            self._activate()

    def _properties(self, number):
        if number == 0:
            return {"children-display": GLib.Variant("s", "submenu")}
        label, _, is_on = self._entries[number - 1]
        if label is None:
            return {"type": GLib.Variant("s", "separator")}
        properties = {"label": GLib.Variant("s", label)}
        if is_on:
            properties["toggle-type"] = GLib.Variant("s", "checkmark")
            properties["toggle-state"] = GLib.Variant("i", int(is_on()))
        return properties

    def _on_menu_call(self, _bus, _sender, _path, _interface, method, arguments, call):
        arguments = arguments.unpack()
        everything = range(len(self._entries) + 1)
        answer = None
        if method == "GetLayout":
            parent, depth, _ = arguments
            children = [] if parent or not depth else [
                GLib.Variant("(ia{sv}av)", (n, self._properties(n), [])) for n in everything[1:]]
            parent = parent if parent in everything else 0
            answer = GLib.Variant("(u(ia{sv}av))", (self._revision, (parent, self._properties(parent), children)))
        elif method == "GetGroupProperties":
            wanted = [n for n in arguments[0] if n in everything] or everything
            answer = GLib.Variant("(a(ia{sv}))", ([(n, self._properties(n)) for n in wanted],))
        elif method == "GetProperty":
            number, name = arguments
            value = self._properties(number).get(name) if number in everything else None
            answer = GLib.Variant("(v)", (value or GLib.Variant("s", ""),))
        elif method == "EventGroup":
            answer = GLib.Variant("(ai)", ([],))
        elif method == "AboutToShow":
            answer = GLib.Variant("(b)", (False,))
        elif method == "AboutToShowGroup":
            answer = GLib.Variant("(aiai)", ([], []))
        call.return_value(answer)

        events = {"Event": [arguments], "EventGroup": arguments[0] if arguments else []}.get(method, [])
        for number, event, *_ in events:
            if event == "clicked" and number in everything[1:] and self._entries[number - 1][1]:
                self._entries[number - 1][1]()
                # A check mark may have changed.
                self._revision += 1
                self._bus.emit_signal(None, MENU_PATH, "com.canonical.dbusmenu", "LayoutUpdated",
                                      GLib.Variant("(ui)", (self._revision, 0)))
