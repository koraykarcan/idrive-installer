# From EntryNav2-CarPlay (https://github.com/oguzkarcan/EntryNav2-CarPlay), GPL-3.0. Changes: NOTICE.md.
# Starts the staged job script so that it does not depend on this connection.
trap '' HUP INT TERM
cd /
# systemd can stop every process of a login when it ends. This shell leaves that group before it starts
# anything, so nothing of the job is ever in it.
(echo "$$" > "$R/sys/fs/cgroup/systemd/tasks") 2>/dev/null
# A damaged script must not run as root.
set -- $(cksum < "$STAGE/job.sh")
if [ "$1 $2" != "$JOB_CRC $JOB_SIZE" ]; then
    echo "@@failed"
    echo "The job script is damaged." >&2
    exit 1
fi
# The job takes the lock by itself and then answers here. Without an answer this ends when the job does.
# The last word is for pid_is_job.
answer=$( (exec sh "$STAGE/job.sh" "$JOB_ACTION" "$JOB_KEEP" "$JOB_ID" carplay-installer) </dev/null 2>&1 &)
case "$answer" in
    *@@started*) echo "@@started" ;;
    *@@busy*) echo "@@busy" ;;
    *)
        echo "@@failed"
        echo "$answer" >&2
        exit 1 ;;
esac
exit 0
