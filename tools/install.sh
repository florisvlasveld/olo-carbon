#!/bin/sh
# Installs Carbon for Olo for this account: its programs in PREFIX/bin, its
# desktop entry and its icon under PREFIX/share. PREFIX is ~/.local unless
# given. Run it from the unpacked folder:
#
#   ./install.sh [PREFIX]
#
# The programs go in under a new name first and are then renamed over the old
# ones. A service that is running sees that and starts itself again as the new
# one, but never while it records or transcribes. A window that is open stays
# the old one until it is closed.
set -eu
PREFIX=${1:-$HOME/.local}
case $PREFIX in /*) ;; *) PREFIX=$(pwd)/$PREFIX ;; esac
HERE=$(cd "$(dirname "$0")" && pwd)
ID=io.github.florisvlasveld.Carbon
OLD=; [ -e "$PREFIX/bin/carbon" ] && OLD=1
mkdir -p "$PREFIX/bin" "$PREFIX/share/applications" "$PREFIX/share/icons/hicolor/scalable/apps"
# (The engine first: the service starts again when it sees the new carbon.)
for program in carbon-engine carbon; do
    cp "$HERE/bin/$program" "$PREFIX/bin/.$program.new"
    chmod 755 "$PREFIX/bin/.$program.new"
    mv -f "$PREFIX/bin/.$program.new" "$PREFIX/bin/$program"
done
# (By its path: Olo's session has only Olo's own folder on PATH.)
sed "s|^Exec=carbon|Exec=$PREFIX/bin/carbon|" "$HERE/share/applications/$ID.desktop" > "$PREFIX/share/applications/$ID.desktop"
cp "$HERE/share/icons/hicolor/scalable/apps/$ID.svg" "$PREFIX/share/icons/hicolor/scalable/apps/$ID.svg"
echo "Carbon is installed in $PREFIX ($(cat "$HERE/BUILT-FOR" 2> /dev/null || echo 'Olo release unknown'))."
if [ -n "$OLD" ]; then
    echo "A Carbon window that is open is still the old version. Close it and open Carbon again."
fi
echo "Start it from Deskbar's Olo menu, under Other Applications, or run carbon in Terminal."
echo "Choose a model first, in Carbon > Models. A small service starts with Carbon and at each login."
