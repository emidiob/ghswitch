#!/bin/sh
# Costruisce l'app da far scaricare (`download/ghswitch-mac.zip`): senza firma personale e senza i
# percorsi di questo computer dentro il programma.
set -eu
cd "$(dirname "$0")"
root=$(cd .. && pwd)
unset APPLE_SIGNING_IDENTITY APPLE_CERTIFICATE APPLE_ID APPLE_TEAM_ID 2>/dev/null || true
sep=$(printf '\037')
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home${sep}--remap-path-prefix=$root=/ghswitch"
# Una cartella sua: la versione firmata per questo Mac resta dov'è.
export CARGO_TARGET_DIR="$root/target/pacchetto"
npx @tauri-apps/cli@2 build
app="$CARGO_TARGET_DIR/release/bundle/macos/ghswitch.app"
codesign --verify --deep --strict "$app"
if grep -raqF "$HOME" "$app"; then
    echo "L'app contiene ancora il percorso $HOME: non la metto in download/." >&2
    exit 1
fi
mkdir -p "$root/download"
rm -f "$root/download/ghswitch-mac.zip"
ditto -c -k --norsrc --noextattr --keepParent "$app" "$root/download/ghswitch-mac.zip"
ls -lh "$root/download/ghswitch-mac.zip"
