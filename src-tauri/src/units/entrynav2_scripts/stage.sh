# From EntryNav2-CarPlay (https://github.com/oguzkarcan/EntryNav2-CarPlay), GPL-3.0. Changes: NOTICE.md.
# Makes an empty staging folder and prints the free space. A job that runs still reads the old one.
if ! take_lock; then
    echo "@@busy"
    exit 0
fi
# Old uploads would make the numbers wrong. They are ours and are sent again for every operation.
rm -rf "$R/tmp/carplay-stage" "$R/tmp/carplay-upload.tar.gz" "$R/tmp/carplay-settings.tar"
# For root only. Without -p it fails if something is there again, also a link to another place.
(umask 077; mkdir "$STAGE")
made=$?
drop_lock
[ "$made" = 0 ] || exit 1
echo "@@tmp"
df -k "$R/tmp"
echo "@@root"
df -k "$R/"
echo "@@data"
df -k "$R/var/local/data"
echo "@@used"
for p in "$R/$OPT_REL" "$R/$PLUGIN_REL"; do
    [ -d "$p" ] && du -sk "$p"
done
echo "@@backup"
[ -d "$BACKUP" ] && du -sk "$BACKUP"
echo "@@end"
exit 0
