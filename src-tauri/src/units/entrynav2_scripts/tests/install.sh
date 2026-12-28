#!/bin/sh
# Stands in for deploy/install.sh of a CarPlay package in the tests: the same files, manifest and backup
# (compare EntryNav2-CarPlay v0.4.3). Files in the temporary root make it fail or wait half way:
#   fail-copy   the second plugin file is cut off, as on a full partition
#   wait-copy   wait there until the file is gone
#   wrong-copy  the udev rule is not the one of the package
#   link-copy   the setting "usb" becomes a link to the path in this file
set -eu
R=${CARPLAY_ROOT:?}
STAGE=
KEEP=0
DRY=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        --stage) STAGE=$2; shift ;;
        --mode) shift ;;
        --keep-config) KEEP=1 ;;
        --dry-run) DRY=1 ;;
    esac
    shift
done
DEPLOY=${0%/*}
B=$R/var/local/data/CarPlay/.install-backup
PLUGIN=opt/hmi/data/ro/Plugins/EntryCarPlay
[ ! -f "$B/manifest.txt" ] || { echo "install.sh: existing backup found" >&2; exit 1; }
[ "$DRY" = 0 ] || exit 0
mkdir -p "$B/files"
: > "$B/manifest.txt"
: > "$B/created_dirs.txt"

make_dir() {
    [ ! -d "$R/$1" ] || return 0
    case "$1" in */*) make_dir "${1%/*}" ;; esac
    mkdir "$R/$1"
    echo "$1" >> "$B/created_dirs.txt"
}

record() {
    if [ -e "$R/$1" ]; then
        mkdir -p "$B/files/${1%/*}"
        cp -p "$R/$1" "$B/files/$1"
        echo "RESTORE 0644 $1" >> "$B/manifest.txt"
    else
        echo "REMOVE $1" >> "$B/manifest.txt"
    fi
}

put() {
    make_dir "${2%/*}"
    record "$2"
    cp "$1" "$R/$2"
    chmod "$3" "$R/$2"
}

put "$STAGE/opt/carplay/carplayd" opt/carplay/carplayd 0755
n=0
for f in "$STAGE/$PLUGIN"/*; do
    n=$((n + 1))
    if [ "$n" = 2 ] && [ -e "$R/fail-copy" ]; then
        echo "REMOVE $PLUGIN/${f##*/}" >> "$B/manifest.txt"
        echo half > "$R/$PLUGIN/${f##*/}"
        echo "cp: write error: No space left on device" >&2
        exit 1
    fi
    if [ "$n" = 2 ] && [ -e "$R/wait-copy" ]; then
        echo "$$" > "$R/waiting"
        while [ -e "$R/wait-copy" ]; do sleep 1; done
    fi
    put "$f" "$PLUGIN/${f##*/}" 0644
done
echo "REMOVE opt/carplay/.installed-by-entrycarplay" >> "$B/manifest.txt"
echo now > "$R/opt/carplay/.installed-by-entrycarplay"
if [ -d "$R/etc/systemd/system" ] && [ -f "$DEPLOY/entry-carplay.service" ]; then
    put "$DEPLOY/entry-carplay.service" etc/systemd/system/entry-carplay.service 0644
fi
if [ "$KEEP" = 0 ] || [ ! -e "$R/var/local/data/CarPlay/carplay.conf" ]; then
    record var/local/data/CarPlay/carplay.conf
    echo wired=0 > "$R/var/local/data/CarPlay/carplay.conf"
fi
RULE=etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules
[ ! -f "$DEPLOY/${RULE##*/}" ] || put "$DEPLOY/${RULE##*/}" "$RULE" 0644
[ ! -e "$R/wrong-copy" ] || echo wrong > "$R/$RULE"
if [ -e "$R/link-copy" ]; then
    rm -f "$R/var/local/data/CarPlay/usb"
    ln -s "$(cat "$R/link-copy")" "$R/var/local/data/CarPlay/usb"
fi
cp -p "$DEPLOY/uninstall.sh" "$B/uninstall.sh"
