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

# A process id can be used again by another program, so look at the command line too. The job has this
# name in its path, and every command of the app has it in the first lines of its text (old kernels show
# only the first 4096 bytes).
pid_is_job() {
    case "$1" in
        ''|*[!0-9]*) return 1 ;;
    esac
    kill -0 "$1" 2>/dev/null || return 1
    if [ -r "/proc/$1/cmdline" ]; then
        tr '\000' ' ' < "/proc/$1/cmdline" 2>/dev/null | grep -q carplay-installer || return 1
    fi
    return 0
}

lock_pid() {
    cat "$LOCK/pid" 2>/dev/null
}

job_running() {
    _jr=gone
    [ -d "$LOCK" ] || return 1
    _jr=$(lock_pid)
    for _ in 1 2 3 4 5; do
        [ -z "$_jr" ] || break
        # The lock is there, its pid file is written a moment later.
        sleep 1
        [ -d "$LOCK" ] || { _jr=gone; return 1; }
        _jr=$(lock_pid)
    done
    pid_is_job "$_jr"
}

# Names the owner of the lock: first the command that took it, later the job.
own_lock() {
    (echo "$1" > "$LOCK/pid.$$" && mv -f "$LOCK/pid.$$" "$LOCK/pid") 2>/dev/null
}

drop_lock() {
    rm -rf "$R/tmp/carplay-installer.lock"
}

# Whoever starts a job or touches the staging folder needs the lock.
take_lock() {
    if mkdir "$LOCK" 2>/dev/null; then
        own_lock "$$" && return 0
        drop_lock
        return 1
    fi
    job_running && return 1
    # The owner is gone. Only one command at a time may take its lock over, and the folder stays where
    # it is, so nobody can make a new one in between.
    mkdir "$LOCK.take" 2>/dev/null || return 1
    _tl=1
    # Look again: the lock is free only if it still names the same owner after that one is gone.
    if ! job_running && [ -d "$LOCK" ] && [ "$(lock_pid)" = "$_jr" ] && own_lock "$$"; then
        _tl=0
    fi
    rmdir "$LOCK.take"
    return $_tl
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
