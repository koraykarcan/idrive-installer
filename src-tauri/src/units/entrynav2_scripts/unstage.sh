# Removes the staging folder, unless a job runs: it still reads from there.
# In a full /tmp the lock has no room for its number, and this makes some.
take_lock 2>/dev/null || [ -n "$alone" ] || exit 0
rm -rf "$R/tmp/carplay-stage"
exit 0
