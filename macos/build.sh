#!/bin/bash
# Builds "Note Search.app" in target/. Needs Xcode or its command line tools.
# SIGN_IDENTITY names a certificate to sign with; the default is none (ad hoc).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
app="../target/Note Search.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/"
swiftc -O -swift-version 5 -enable-bare-slash-regex -target "$(uname -m)-apple-macos14" \
  main.swift QuickSearch.swift Completion.swift Preview.swift Pictures.swift Sources.swift -o "$app/Contents/MacOS/NoteSearch"
codesign --force --sign "${SIGN_IDENTITY:--}" "$app"
echo "Built $(cd "$app" && pwd)"
