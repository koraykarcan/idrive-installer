# Removes the staging folder, unless a job runs: it still reads from there.
take_lock 2>/dev/null || exit 0
rm -rf "$R/tmp/carplay-stage"
exit 0
