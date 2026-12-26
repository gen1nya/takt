#!/bin/sh
set -eu
cd "$(dirname "$0")"
case "${1:-}" in
    --binary) executable=./takt ;;
    '') cargo build --release --locked; executable=target/release/takt ;;
    *) echo "Usage: sh install.sh [--binary]" >&2; exit 2 ;;
esac
test -x "$executable" || { echo "Missing executable: $executable" >&2; exit 1; }
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
bin="$HOME/.local/bin/takt"
id=local.takt.Player
install -Dm755 "$executable" "$bin"
install -Dm644 "data/$id.svg" "$data/icons/hicolor/scalable/apps/$id.svg"
# Without an explicit default, even registering a per-user .desktop file
# can take precedence over a system-wide application. Leave those types
# to the separate Dolphin action, which never affects double-clicks.
types=$(sed -n 's/^MimeType=//p' "data/$id.desktop")
defaults=${XDG_CONFIG_HOME:-"$HOME/.config"}/mimeapps.list
if [ ! -r "$defaults" ]; then defaults=/dev/null; fi
safe=$(awk -F= -v types="$types" '
    /^\[/ { active = ($0 == "[Default Applications]") }
    active && $2 != "" && index(";" types, ";" $1 ";") { printf "%s;", $1 }
' "$defaults")
if [ -n "$safe" ]; then
    set -- --set-key=MimeType --set-value="$safe"
else
    set -- --remove-key=MimeType
fi
desktop-file-install --dir="$data/applications" --set-key=Exec --set-value="\"$bin\" %F" "$@" "data/$id.desktop"
update-desktop-database "$data/applications"
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    menu="$data/kio/servicemenus"
    mkdir -p "$menu"
    cat > "$menu/$id.desktop" <<MENU
[Desktop Entry]
Type=Service
X-KDE-ServiceTypes=KonqPopupMenu/Plugin
X-KDE-Protocol=file
X-KDE-Priority=TopLevel
MimeType=${types}inode/directory;
Actions=playInTakt;enqueueInTakt;

[Desktop Action playInTakt]
Name=Слушать в «Такте»
Icon=$id
Exec="$bin" %F

[Desktop Action enqueueInTakt]
Name=Добавить в очередь «Такта»
Icon=$id
Exec="$bin" --enqueue %F
MENU
    chmod 755 "$menu/$id.desktop"
    kbuildsycoca6
fi
printf 'Установлен %s\n' "$bin"
