"""A result as a picture: documents and images with their first page, other
files with the start of their text."""

from gi.repository import Adw, Gdk, GdkPixbuf, Gio, GLib, Gtk, Pango

WIDTH, HEIGHT = 122, 158

CSS = """
.quick-search flowbox > flowboxchild { padding: 6px; border-radius: 7px; background: none; }
.quick-search flowbox > flowboxchild:selected { background: alpha(@accent_bg_color, 0.35); }
.quick-search .page { background: white; color: #333; padding: 8px; border: 1px solid alpha(black, 0.2); }
.quick-search .page .title { font-size: 10px; font-weight: 600; }
.quick-search .page .start { font-size: 6px; }
"""


def picture(match, server, cancellable):
    place = Adw.Bin(width_request=WIDTH, height_request=HEIGHT, halign=Gtk.Align.CENTER, overflow=Gtk.Overflow.HIDDEN,
                    tooltip_text=f"{match['title']}\n{match['filename']}")
    if not match["preview"]:
        place.set_child(_page(match))
        return place

    def scaled(_, result):
        try:
            image = GdkPixbuf.Pixbuf.new_from_stream_finish(result)
        except GLib.Error:
            if not cancellable.is_cancelled():
                place.set_child(_page(match))
            return
        texture = Gdk.Texture.new_for_pixbuf(image.apply_embedded_orientation() or image)
        place.set_child(Gtk.Picture(paintable=texture, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER))

    def done(data):
        if not data:
            return place.set_child(_page(match))
        # Photos would need a lot of memory in full size. Twice the size for sharp screens.
        GdkPixbuf.Pixbuf.new_from_stream_at_scale_async(
            Gio.MemoryInputStream.new_from_bytes(data), 2 * WIDTH, 2 * HEIGHT, True, cancellable, scaled)

    place.set_child(Gtk.Spinner(spinning=True, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER))
    server.picture(match["filename"], done, cancellable)
    return place


def _page(match):
    def text(content, name, **properties):
        return Gtk.Label(label=content, css_classes=[name], xalign=0, wrap=True,
                         wrap_mode=Pango.WrapMode.WORD_CHAR, max_width_chars=1, **properties)

    page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5, css_classes=["page"])
    page.append(text(match["title"], "title", lines=3, ellipsize=Pango.EllipsizeMode.END))
    page.append(text((match["start"] or "").strip(), "start"))
    # Cuts off what is too long; nothing is scrolled.
    return Gtk.ScrolledWindow(child=page, can_target=False, width_request=WIDTH, height_request=HEIGHT,
                              hscrollbar_policy=Gtk.PolicyType.NEVER, vscrollbar_policy=Gtk.PolicyType.EXTERNAL)
