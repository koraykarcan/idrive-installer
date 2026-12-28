# Removes the staging folder, unless a job runs: it still reads from there.
take_lock || exit 0
rm -rf "$R/tmp/carplay-stage"
drop_lock
exit 0
