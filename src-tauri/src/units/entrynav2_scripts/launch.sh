# From EntryNav2-CarPlay (https://github.com/oguzkarcan/EntryNav2-CarPlay), GPL-3.0. Changes: NOTICE.md.
# Starts the staged job script so that it does not depend on this connection.
trap '' HUP INT TERM
give_up() {
    drop_lock
    echo "@@failed"
    exit 1
}
if ! take_lock; then
    echo "@@busy"
    exit 0
fi
rm -rf "$R/tmp/carplay-installer"
(umask 077; mkdir "$JOB" && cp "$STAGE/job.sh" "$JOB/job.sh") || give_up
# A damaged script must not run as root.
set -- $(cksum < "$JOB/job.sh")
[ "$1 $2" = "$JOB_CRC $JOB_SIZE" ] || give_up
echo "$JOB_ID" > "$JOB/id" || give_up
(
    trap '' HUP INT TERM
    cd /
    exec sh "$JOB/job.sh" "$JOB_ACTION" "$JOB_KEEP"
) </dev/null >"$JOB/log" 2>&1 &
pid=$!
# systemd can stop every process of a login when it ends, so leave that group.
if [ -z "$R" ] && [ -w /sys/fs/cgroup/systemd/tasks ]; then
    (echo "$pid" > /sys/fs/cgroup/systemd/tasks) 2>/dev/null || :
fi
# The job can be done already, and its lock gone. If its pid cannot be written, stay as the owner.
if [ "$(lock_pid)" = "$$" ]; then
    own_lock "$pid" || wait "$pid"
fi
echo "@@started"
exit 0
