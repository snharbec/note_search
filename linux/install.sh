#!/bin/bash
# Installs the quick search window for this user, in ~/.local.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
/usr/bin/python3 - <<'PY' || { echo "Missing: see the packages in README.md, Quick Search Window (Linux)" >&2; exit 1; }
from ctypes import CDLL
CDLL("libgtk4-layer-shell.so.0")
import gi
for name, version in (("Gtk", "4.0"), ("Adw", "1"), ("Gtk4LayerShell", "1.0"), ("WebKit", "6.0"), ("Soup", "3.0")):
    gi.require_version(name, version)
PY
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$data/note-search-quick"
bin="$HOME/.local/bin"
mkdir -p "$app" "$bin" "$data/applications"
install -m 755 note-search-quick "$app/"
install -m 644 completion.py pictures.py preview.py quick_search.py server.py sources.py tray.py "$app/"
ln -sf "$app/note-search-quick" "$bin/note-search-quick"
cat > "$data/applications/com.note_search.quick.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Note Search
Comment=Search notes and documents
Exec="$bin/note-search-quick"
Icon=system-search
Categories=Utility;
EOF
echo "Installed $bin/note-search-quick"
