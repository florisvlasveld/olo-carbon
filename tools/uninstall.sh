#!/bin/sh
# Takes away what install.sh put in PREFIX (~/.local unless given), and the
# login item that starts the service. Stop a recording first.
#
#   ./uninstall.sh [PREFIX]
#
# Your transcripts stay in ~/Documents/Carbon. The recordings, the settings and
# the models you downloaded stay too.
set -eu
PREFIX=${1:-$HOME/.local}
case $PREFIX in /*) ;; *) PREFIX=$(pwd)/$PREFIX ;; esac
ID=io.github.florisvlasveld.Carbon
rm -f "$PREFIX/bin/carbon" "$PREFIX/bin/carbon-engine" \
    "$PREFIX/share/applications/$ID.desktop" "$PREFIX/share/icons/hicolor/scalable/apps/$ID.svg"
# (A Carbon somewhere else keeps its login item.)
ITEM="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/$ID.Service.desktop"
if grep -qF "\"$PREFIX/bin/carbon\"" "$ITEM" 2> /dev/null; then rm -f "$ITEM"; fi
echo "Carbon is removed from $PREFIX."
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/carbon"
if [ -d "$DATA" ]; then
    echo "Recordings and models are still in $DATA ($(du -sh "$DATA" | cut -f1)). Nothing deletes old sound any more, so delete that folder if you no longer need it."
fi
echo "The service ends by itself, after a recording if one is being made."
