#!/bin/sh
# Build the web editor and the Tauri host, put them together in
# target/tauri-dev, and start the Mac app. Run it from anywhere in the
# repository. See "Quick start from a checkout" in README.md.
set -eu

if [ "$(uname -s)" != "Darwin" ]; then
    echo "This script builds the Mac app. On Windows, use cargo review (see README.md)." >&2
    exit 1
fi

cd "$(dirname "$0")/.."

if command -v trunk >/dev/null 2>&1; then
    trunk=trunk
elif [ -x target/local-tools/trunk ]; then
    trunk=target/local-tools/trunk
else
    echo "Trunk isn't installed. Run: cargo install trunk --version 0.21.14 --locked" >&2
    exit 1
fi

# Trunk accepts only true or false here, and some shells set NO_COLOR=1.
if [ -n "${NO_COLOR:-}" ]; then
    export NO_COLOR=true
fi

echo "Building the web editor. The first build takes a few minutes."
"$trunk" build --locked --dist target/preview

echo "Building the Mac app."
cargo build --locked --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target

app=target/tauri-dev
rm -rf "$app/runtime/web"
mkdir -p "$app/runtime/web"
cp -R target/preview/. "$app/runtime/web/"
cp src-tauri/target/debug/asciidoc-editor-review "$app/AsciiDoc Editor"

echo "Starting $app/AsciiDoc Editor. Choose Quit in the app to stop it."
exec "$app/AsciiDoc Editor"
