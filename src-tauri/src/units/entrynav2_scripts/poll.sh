# From EntryNav2-CarPlay (https://github.com/oguzkarcan/EntryNav2-CarPlay), GPL-3.0. Changes: NOTICE.md.
if [ "$(cat "$JOB/id" 2>/dev/null)" != "$JOB_ID" ]; then
    echo "@@job none - -"
    exit 0
fi
# Ask for the process first: the exit file is written before the job ends.
if job_running; then run=running; else run=ended; fi
code=$(cat "$JOB/exit" 2>/dev/null)
state=$(cat "$JOB/state" 2>/dev/null)
echo "@@job $run ${code:--} ${state:--}"
cat "$JOB/log"
exit 0
