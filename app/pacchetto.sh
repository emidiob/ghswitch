#!/bin/sh
# Costruisce il pacchetto da far scaricare (`download/ghswitch-mac.dmg`), per Mac con lo stesso chip di
# questo: senza firma personale e senza i percorsi di questo computer dentro il programma.
set -eu
cd "$(dirname "$0")"
root=$(cd .. && pwd)
unset APPLE_SIGNING_IDENTITY APPLE_CERTIFICATE APPLE_ID APPLE_TEAM_ID 2>/dev/null || true
sep=$(printf '\037')
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home${sep}--remap-path-prefix=$root=/ghswitch"
# Una cartella sua: la versione firmata per questo Mac resta dov'è.
export CARGO_TARGET_DIR="$root/target/pacchetto"
# Il numero del repo, per avvisare quando esce una versione nuova. GitHub lo dice solo se è pubblico:
# finché non lo è, l'app non cerca aggiornamenti.
repo=$(git -C "$root" remote get-url origin 2>/dev/null | sed -n 's#^https://github.com/\(.*\)\.git$#\1#p')
GHSWITCH_REPO_ID=$(curl -fsS -m 15 "https://api.github.com/repos/$repo" 2>/dev/null |
    sed -n 's/^  "id": \([0-9]*\),$/\1/p' | head -n 1)
export GHSWITCH_REPO_ID
[ -n "$GHSWITCH_REPO_ID" ] || echo "Il repo non è pubblico: questa versione non cercherà aggiornamenti." >&2
python3 licenze.py
npx @tauri-apps/cli@2 build
app="$CARGO_TARGET_DIR/release/bundle/macos/ghswitch.app"
codesign --verify --deep --strict "$app"
if grep -raqF "$HOME" "$app"; then
    echo "L'app contiene ancora il percorso $HOME: non la metto in download/." >&2
    exit 1
fi
# Il pacchetto: l'app accanto alla cartella Applicazioni, dove trascinarla.
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
ditto --norsrc --noextattr "$app" "$stage/ghswitch.app"
ln -s /Applications "$stage/Applications"
mkdir -p "$root/download"
hdiutil create -quiet -ov -volname ghswitch -srcfolder "$stage" -fs HFS+ -format UDZO \
    "$root/download/ghswitch-mac.dmg"
hdiutil verify -quiet "$root/download/ghswitch-mac.dmg"
ls -lh "$root/download/ghswitch-mac.dmg"
