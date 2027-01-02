"""A result as a picture: documents and images with their first page, other
files with the start of their text."""

import time

from gi.repository import Adw, Gdk, GdkPixbuf, Gio, GLib, Gtk, Pango

# How many pictures are next to each other, and so their size.
COLUMNS = range(1, 6)


def size(columns):
    """Width and height of a picture in the 430 wide list, without the space around it."""
    width = 414 // columns - 14
    return width, round(width * 1.3)


CSS = """
.quick-search flowbox > flowboxchild { padding: 6px; border-radius: 7px; background: none; }
.quick-search flowbox > flowboxchild:selected { background: alpha(@accent_bg_color, 0.35); }
.quick-search .page { background: white; color: #333; padding: 0.8em; border: 1px solid alpha(black, 0.2); }
.quick-search .page .title { font-size: 1em; font-weight: 600; }
.quick-search .page .start { font-size: 0.6em; }
.quick-search .page.mail .title { font-size: 0.8em; }
.quick-search .page.mail .start { font-size: 0.55em; border-top: 1px solid alpha(black, 0.15); padding-top: 0.9em; }
.quick-search .page .from { font-size: 0.6em; font-weight: 600; }
.quick-search .page .small { font-size: 0.5em; }
.quick-search .page .initial {
  font-size: 0.7em; min-width: 2em; min-height: 2em; border-radius: 1em; background: #175e8d; color: white;
}
""" + "".join(f".quick-search .columns-{n} .page {{ font-size: {size(n)[0] / 12.2:.1f}px; }}\n" for n in COLUMNS)


def picture(match, server, cancellable, columns):
    width, height = size(columns)
    place = Adw.Bin(width_request=width, height_request=height, halign=Gtk.Align.CENTER, overflow=Gtk.Overflow.HIDDEN,
                    tooltip_text=f"{match['title']}\n{match['filename']}")
    if not match["preview"]:
        place.set_child(_page(match, columns))
        return place

    def scaled(_, result):
        try:
            image = GdkPixbuf.Pixbuf.new_from_stream_finish(result)
        except GLib.Error:
            if not cancellable.is_cancelled():
                place.set_child(_page(match, columns))
            return
        texture = Gdk.Texture.new_for_pixbuf(image.apply_embedded_orientation() or image)
        place.set_child(Gtk.Picture(paintable=texture, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER))

    def done(data):
        if not data:
            return place.set_child(_page(match, columns))
        # Photos would need a lot of memory in full size. Twice the size for sharp screens.
        GdkPixbuf.Pixbuf.new_from_stream_at_scale_async(
            Gio.MemoryInputStream.new_from_bytes(data), 2 * width, 2 * height, True, cancellable, scaled)

    place.set_child(Gtk.Spinner(spinning=True, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER))
    server.picture(match["filename"], done, cancellable)
    return place


def _page(match, columns):
    width, height = size(columns)
    unit = width / 122

    def text(content, name, **properties):
        return Gtk.Label(label=content, css_classes=[name], xalign=0, wrap=True,
                         wrap_mode=Pango.WrapMode.WORD_CHAR, max_width_chars=1, **properties)

    def line(content, name):
        return Gtk.Label(label=content, css_classes=[name], xalign=0, ellipsize=Pango.EllipsizeMode.END)

    page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=round(5 * unit), css_classes=["page"])
    mail = match.get("mail")
    page.append(text(match["title"], "title", lines=2 if mail else 3, ellipsize=Pango.EllipsizeMode.END))
    if mail:
        page.add_css_class("mail")
        people = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, valign=Gtk.Align.CENTER)
        people.append(line(mail["from"], "from"))
        if mail["to"]:
            people.append(line(f"To: {mail['to']}", "small"))
        if match["updated"]:
            people.append(line(time.strftime("%x %H:%M", time.localtime(match["updated"])), "small"))
        top = Gtk.Box(spacing=round(4 * unit))
        top.append(Gtk.Label(label=next((c for c in mail["from"] if c.isalnum()), "?").upper(),
                             css_classes=["initial"], valign=Gtk.Align.CENTER))
        top.append(people)
        page.append(top)
        if mail["attachments"]:
            page.append(line(f"📎 {mail['attachments']}", "small"))
    page.append(text((match["start"] or "").strip(), "start"))
    # Cuts off what is too long; nothing is scrolled.
    return Gtk.ScrolledWindow(child=page, can_target=False, width_request=width, height_request=height,
                              hscrollbar_policy=Gtk.PolicyType.NEVER, vscrollbar_policy=Gtk.PolicyType.EXTERNAL)
