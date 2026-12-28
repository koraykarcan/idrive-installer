# From EntryNav2-CarPlay (https://github.com/oguzkarcan/EntryNav2-CarPlay), GPL-3.0. Changes: NOTICE.md.
# Shared by every command the app runs on the head unit (BusyBox 1.21 ash).
# CARPLAY_ROOT is not set on a real unit. Tests use it to work in a temporary directory, in the same
# way as install.sh and uninstall.sh.
# The BusyBox on the unit has no "head -c" and no "head -N". Do not use head, tail, nohup, setsid,
# timeout or readlink here.
R=${CARPLAY_ROOT:-}
R=${R%/}
PATH=${PATH:-/usr/bin:/bin}:/usr/sbin:/sbin:/usr/bin:/bin
export PATH
umask 022

DATA_REL=var/local/data/CarPlay
OPT_REL=opt/carplay
PLUGIN_REL=opt/hmi/data/ro/Plugins/EntryCarPlay
SERVICE_REL=etc/systemd/system/entry-carplay.service
UDEV_REL=etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules
DATA=$R/$DATA_REL
BACKUP=$DATA/.install-backup
STAGE=$R/tmp/carplay-stage
ARCHIVE=$R/tmp/carplay-upload.tar.gz
SAVED=$R/tmp/carplay-settings
JOB=$R/tmp/carplay-installer
LOCK=$R/tmp/carplay-installer.lock
CARLIBS=/usr/local/lib:/opt/hmi/lib:/usr/lib:/lib

have_install() {
    [ -f "$BACKUP/manifest.txt" ] || [ -e "$R/$OPT_REL/carplayd" ] || [ -d "$R/$PLUGIN_REL" ]
}

# The lock is the file $LOCK/pid, held open as number 9. A command has the lock when it opened the file and
# after that found no other process with it open: of two commands, the later one always finds the other.
# What a command starts inherits the open file, and the system closes it when a process ends, in whatever
# way. So no lock stays behind without an owner, and nobody ever has to clean one up or take one over.
# Never remove the file: another one in its place would be a second lock. And never write 9>&- behind a
# command: the shell then closes its own number 9 while the command runs, and others do not find it.

# Sets pids to all processes that have the lock file open. It starts none, because that one would have it too.
find_pids() {
    pids=
    for _fp in /proc/[0-9]*/fd/9; do
        [ "$_fp" -ef "$LOCK/pid" ] || continue
        _fp=${_fp#/proc/}
        pids="$pids ${_fp%%/*}"
    done
}

# Sets mine to 1 if this shell has the lock file open, and holder to the lowest number of the others.
# One look can miss a process that was started during it, if the one that started it was killed before its
# turn came. The second look finds it.
look_at_lock() {
    find_pids
    _first=$pids
    find_pids
    mine=
    holder=
    for _ll in $_first $pids; do
        if [ "$_ll" = "$$" ]; then
            mine=1
        elif [ -z "$holder" ] || [ "$_ll" -lt "$holder" ]; then
            holder=$_ll
        fi
    done
}

# The EntryNav2-CarPlay app uses the same folder and knows the owner only by the number in the file. Its job
# has this name in its path, and so has every command here in the first lines of its text (old kernels show
# only the first 4096 bytes).
pid_is_job() {
    case "$1" in
        ''|"$$"|*[!0-9]*) return 1 ;;
    esac
    kill -0 "$1" 2>/dev/null || return 1
    if _pj=$(exec 2>/dev/null; tr '\000' ' ' < "/proc/$1/cmdline"); then
        case "$_pj" in
            *carplay-installer*) return 0 ;;
        esac
        return 1
    fi
    # Either it ended after the first question, or its command line cannot be read. Then it counts as a job.
    kill -0 "$1" 2>/dev/null
}

job_running() {
    look_at_lock
    [ -n "$holder" ] || pid_is_job "$(cat "$LOCK/pid" 2>/dev/null)"
}

# Whoever starts a job or touches the staging folder needs the lock, and has it until it ends.
# Returns 1 if somebody else has it, and 2 if there can be no lock. If only the number could not be written,
# alone is 1 then: the file stays open, so no other command here gets the lock before this one ends.
take_lock() {
    alone=
    # Nothing is written through a link or in a folder of somebody else.
    if ! (umask 077; [ -d "$LOCK" ] || mkdir "$LOCK"
        [ ! -L "$LOCK" ] && [ -O "$LOCK" ] && [ ! -L "$LOCK/pid" ] && : >> "$LOCK/pid") 2>/dev/null; then
        echo "The lock $LOCK cannot be used. Restart the head unit." >&2
        return 2
    fi
    exec 9>>"$LOCK/pid"
    for _ in 1 2 3 4 5; do
        look_at_lock
        if [ -z "$mine" ]; then
            echo "The head unit does not show who uses $LOCK." >&2
            exec 9>&-
            return 2
        fi
        if [ -z "$holder" ]; then
            if _tl=$(cat "$LOCK/pid"); then
                ! pid_is_job "$_tl" || break
                echo "$$" > "$LOCK/pid" && return 0
                alone=1
            fi
            echo "The lock $LOCK cannot be written. /tmp may be full. Restart the head unit." >&2
            [ -n "$alone" ] || exec 9>&-
            return 2
        fi
        # Commands that try at the same moment find each other. The lowest number waits, the others give up.
        [ "$$" -lt "$holder" ] || break
        sleep 1
    done
    exec 9>&-
    return 1
}

digest() {
    if command -v sha256sum >/dev/null 2>&1; then
        echo "sha256 $(sha256sum < "$1")"
    elif command -v md5sum >/dev/null 2>&1; then
        echo "md5 $(md5sum < "$1")"
    else
        echo "size $(wc -c < "$1")"
    fi
}

same() {
    [ -f "$1" ] && [ -f "$2" ] || return 1
    if command -v cmp >/dev/null 2>&1; then
        cmp -s "$1" "$2"
    else
        [ "$(digest "$1")" = "$(digest "$2")" ]
    fi
}
