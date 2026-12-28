#!/bin/sh
# Installs the latest DevLighten on a Mac:
#   curl -fsSL https://rhenardm.github.io/DevLighten/install.sh | sh
# DEVLIGHTEN_DIR: folder to install into (default: /Applications, or ~/Applications if it is not writable)
set -eu

case "$(defaults read -g AppleLanguages 2>/dev/null | sed -n 2p)" in *fr*) fr=1 ;; *) fr= ;; esac
say() { if [ -n "$fr" ]; then echo "$2"; else echo "$1"; fi; }
fail() { say "$@" >&2; exit 1; }

# Everything is in a function, so that a download cut in the middle runs nothing.
main() {
  [ "$(uname -s)" = Darwin ] || fail \
    "This command is for Mac. Windows and Linux: https://rhenardm.github.io/DevLighten/en/#install" \
    "Cette commande est pour Mac. Windows et Linux : https://rhenardm.github.io/DevLighten/#installer"
  [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 14 ] || fail \
    "DevLighten needs macOS 14 or later." "DevLighten demande macOS 14 ou plus récent."

  dir="${DEVLIGHTEN_DIR:-/Applications}"
  [ -n "${DEVLIGHTEN_DIR:-}" ] || [ -w "$dir" ] || dir="$HOME/Applications"
  mkdir -p "$dir"
  app="$dir/DevLighten.app"
  if [ -e "$app" ]; then
    [ "$(defaults read "$app/Contents/Info" CFBundleIdentifier 2>/dev/null)" = "io.github.devlighten" ] || fail \
      "$app exists and is another app. Nothing was changed." "$app existe et c'est une autre application. Rien n'a été modifié."
    ! pgrep -f "^$app/Contents/MacOS/" >/dev/null || fail \
      "Quit DevLighten, then run this command again." "Quitte DevLighten, puis relance cette commande."
  fi

  releases=https://github.com/rhenardM/DevLighten/releases
  tmp="$(mktemp -d)"
  new="$dir/.DevLighten-$$.app"
  trap 'hdiutil detach -quiet "$tmp/dmg" 2>/dev/null || :; rm -rf "$tmp" "$new"' EXIT
  trap 'exit 1' INT TERM

  latest="$(curl -fsSL -o /dev/null -w '%{url_effective}' "$releases/latest")"
  tag="${latest##*/}"
  file="devlighten-${tag#v}-universal.dmg"
  say "Downloading DevLighten ${tag#v}…" "Téléchargement de DevLighten ${tag#v}…"
  curl -fsSL -o "$tmp/$file" "$releases/download/$tag/$file"
  curl -fsSL -o "$tmp/sums" "$releases/download/$tag/SHA256SUMS.txt"

  want="$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$tmp/sums")"
  got="$(shasum -a 256 "$tmp/$file" | cut -d' ' -f1)"
  [ -n "$want" ] && [ "$want" = "$got" ] || fail \
    "The downloaded file is damaged. Nothing was installed." "Le fichier téléchargé est abîmé. Rien n'a été installé."

  mkdir "$tmp/dmg"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$tmp/dmg" "$tmp/$file"
  # Copied beside the old version first: a failed copy leaves the old version in place.
  ditto "$tmp/dmg/DevLighten.app" "$new"
  codesign --verify --strict --deep "$new"
  rm -rf "$app"
  mv "$new" "$app"

  say "Installed: $app" "Installé : $app"
  open "$app"
}

main
