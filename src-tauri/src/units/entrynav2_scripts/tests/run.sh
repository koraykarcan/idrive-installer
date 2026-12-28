#!/bin/sh
# Runs one test of the head unit scripts in a temporary directory: run.sh NAME
# Every command is put together as entrynav2_job.rs does it and runs with CARPLAY_ROOT, so nothing
# outside that directory is touched. cargo test calls this. It needs no more than a head unit has, so it
# also runs in a BusyBox container.
#   TEST_SH          shell for the unit commands (default: "busybox sh" if there is one, otherwise sh)
#   CARPLAY_PACKAGE  unpacked release archive to use in place of the small package made here
set -u
HERE=$(cd "${0%/*}" && pwd)
SCRIPTS=${HERE%/*}
T=$(mktemp -d "${TMPDIR:-/tmp}/idrive-installer-test.XXXXXX") || exit 1
CARPLAY_ROOT=${T:?}/root
export CARPLAY_ROOT
R=$CARPLAY_ROOT
trap 'rm -rf "${T:?}"' EXIT

if [ -z "${TEST_SH:-}" ]; then
    if busybox sh -c true 2>/dev/null; then TEST_SH='busybox sh'; else TEST_SH=sh; fi
fi
echo "shell: $TEST_SH"
# The job starts with "sh" from the PATH.
mkdir "$T/bin" "$R"
if [ "$TEST_SH" != sh ]; then
    printf '#!/bin/sh\nexec %s "$@"\n' "$TEST_SH" > "$T/bin/sh"
    chmod 755 "$T/bin/sh"
fi
PATH=$T/bin:$PATH
export PATH

STAGE=$R/tmp/carplay-stage
JOB=$R/tmp/carplay-installer
LOCK=$R/tmp/carplay-installer.lock
DATA=$R/var/local/data/CarPlay
BACKUP=$DATA/.install-backup
PLUGIN=$R/opt/hmi/data/ro/Plugins/EntryCarPlay
RULE=$R/etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules

fail() {
    echo "FAILED: $*" >&2
    [ ! -f "$JOB/log" ] || cat "$JOB/log" >&2
    exit 1
}

check() {
    "$@" || fail "$*"
}

check_not() {
    ! "$@" || fail "not: $*"
}

# unit SCRIPT [NAME=VALUE...]
unit() {
    _text=$(cat "$SCRIPTS/common.sh")
    _script=$1
    shift
    for _var in "$@"; do
        _text="$_text
$_var"
    done
    sh -c "$_text
$(cat "$SCRIPTS/$_script")"
}

make_unit() {
    mkdir -p "$R/tmp" "$R/etc/systemd/system" "$R/etc/udev/rules.d" "$R/opt/hmi/data/ro/Plugins/Bmw" \
        "$R/var/local/data" "$R/usr"
    echo bmw > "$R/opt/hmi/data/ro/Plugins/Bmw/Bmw.xml"
    echo bmw > "$R/etc/udev/rules.d/99-ipod.rules"
}

# upload VERSION
upload() {
    unit stage.sh > "$T/space" || fail "staging folder"
    check grep -q '^@@end$' "$T/space"
    if [ -n "${CARPLAY_PACKAGE:-}" ]; then
        cp -R "$CARPLAY_PACKAGE/install-root" "$CARPLAY_PACKAGE/deploy" "$STAGE/"
    else
        _p=$STAGE/install-root/opt/hmi/data/ro/Plugins/EntryCarPlay
        mkdir -p "$STAGE/deploy" "$STAGE/install-root/opt/carplay" "$_p"
        echo "carplayd $1" > "$STAGE/install-root/opt/carplay/carplayd"
        echo "xml $1" > "$_p/EntryCarPlay.xml"
        echo "lib $1" > "$_p/libEntryCarPlay.so"
        echo "only in $1" > "$_p/only-$1"
        echo "service $1" > "$STAGE/deploy/entry-carplay.service"
        echo "rule $1" > "$STAGE/deploy/${RULE##*/}"
        # Published packages carry a script without the checks of ours.
        echo "exit 1 # package $1" > "$STAGE/deploy/uninstall.sh"
        cp "$HERE/install.sh" "$STAGE/deploy/install.sh"
    fi
    cp "$SCRIPTS/uninstall.sh" "$STAGE/uninstall.sh"
    cat "$SCRIPTS/common.sh" "$SCRIPTS/job.sh" > "$STAGE/job.sh"
}

# launch ID ACTION KEEP
launch() {
    # shellcheck disable=SC2046
    set -- "$1" "$2" "$3" $(cat "$SCRIPTS/common.sh" "$SCRIPTS/job.sh" | cksum)
    unit launch.sh "JOB_ACTION=$2" "JOB_KEEP=$3" "JOB_ID=$1" "JOB_CRC=$4" "JOB_SIZE=$5" 2>&1
}

# Waits for the end of job ID and prints "CODE STATE".
result() {
    _n=0
    while [ "$_n" -lt 60 ]; do
        unit poll.sh "JOB_ID=$1" > "$T/poll"
        read -r _mark _run _code _state < "$T/poll"
        if [ "$_run" != running ]; then
            echo "$_code $_state"
            return
        fi
        sleep 1
        _n=$((_n + 1))
    done
    echo "no end"
}

# job ACTION KEEP RESULT
job() {
    check [ "$(launch "id-$1" "$1" "$2")" = @@started ]
    _result=$(result "id-$1")
    [ "$_result" = "$3" ] || fail "$1: '$_result' in place of '$3'"
    check_not [ -e "$LOCK" ]
    check_not [ -e "$LOCK.take" ]
}

no_private_copies() {
    check_not [ -e "$JOB/settings" ]
    check_not [ -e "$JOB/rollback" ]
}

# Names, types and content of everything but /tmp and the files that control the test.
tree() {
    (cd "$R" && find . ! -path './tmp/*' ! -name '*-copy' ! -name waiting | sort | while IFS= read -r f; do
        if [ -f "$f" ]; then echo "$f $(cksum < "$f")"; else echo "$f"; fi
    done)
}

installed_is_staged() {
    check cmp "$STAGE/install-root/opt/carplay/carplayd" "$R/opt/carplay/carplayd"
    for _f in "$STAGE/install-root/opt/hmi/data/ro/Plugins/EntryCarPlay"/*; do
        check cmp "$_f" "$PLUGIN/${_f##*/}"
    done
    check cmp "$STAGE/deploy/${RULE##*/}" "$RULE"
    check cmp "$STAGE/deploy/entry-carplay.service" "$R/etc/systemd/system/entry-carplay.service"
}

user_settings() {
    printf 'wired=1\nwireless=1\n' > "$DATA/carplay.conf"
    echo pairing > "$DATA/controller_pairings.tsv"
}

settings_are_kept() {
    check [ "$(cat "$DATA/carplay.conf")" = "$(printf 'wired=1\nwireless=1\n')" ]
    check [ "$(cat "$DATA/controller_pairings.tsv")" = pairing ]
}

# spy COMMAND ARGUMENTS PATHS: puts a COMMAND in front of the real one that notes in $T/spy which PATHS are
# there when it is called with these first ARGUMENTS for the first time. A BusyBox that always uses its
# own commands never calls it: then there is no note and nothing is checked.
spy() {
    cat > "$T/bin/$1" <<END
#!/bin/sh
case "\$*" in
    "$2"*) [ -e "$T/spy" ] || ls -d $3 > "$T/spy" 2>/dev/null ;;
esac
exec /bin/$1 "\$@"
END
    chmod 755 "$T/bin/$1"
}

spy_saw_nothing() {
    rm "$T/bin/$1"
    [ ! -e "$T/spy" ] || check [ ! -s "$T/spy" ]
}

# Waits until install.sh stops half way.
wait_half_way() {
    _n=0
    while [ ! -s "$R/waiting" ]; do
        [ "$_n" -lt 30 ] || fail "install.sh did not start"
        sleep 1
        _n=$((_n + 1))
    done
}

test_install() {
    upload 1
    check [ "$(ls -ld "$STAGE" | cut -c1-10)" = drwx------ ]
    check unit dryrun.sh JOB_ACTION=install JOB_KEEP=1
    job install 1 "0 installed"
    installed_is_staged
    check [ -f "$BACKUP/manifest.txt" ]
    no_private_copies
}

test_update_keeps_settings() {
    upload 1
    job install 1 "0 installed"
    user_settings
    upload 2
    check unit dryrun.sh JOB_ACTION=install JOB_KEEP=1
    job install 1 "0 installed"
    installed_is_staged
    settings_are_kept
    [ -n "${CARPLAY_PACKAGE:-}" ] || check_not [ -e "$PLUGIN/only-1" ]
    no_private_copies
}

test_failed_copy_brings_the_old_version_back() {
    upload 1
    job install 1 "0 installed"
    user_settings
    tree > "$T/before"
    upload 2
    : > "$R/fail-copy"
    # / may have no room for both versions, so all of the new one goes before the first copy.
    spy cp "-pPR $JOB/rollback/" "$R/opt/carplay $PLUGIN"
    job install 1 "1 rolled_back"
    spy_saw_nothing cp
    tree > "$T/after"
    check diff "$T/before" "$T/after"
    no_private_copies
}

test_failed_first_install_leaves_nothing() {
    tree > "$T/before"
    upload 1
    : > "$R/fail-copy"
    job install 1 "1 not_installed"
    # The empty data directory may stay: with --keep-data it is not removed.
    rmdir "$DATA" 2>/dev/null
    tree > "$T/after"
    check diff "$T/before" "$T/after"
    no_private_copies
}

test_wrong_file_brings_the_old_version_back() {
    upload 1
    job install 1 "0 installed"
    user_settings
    tree > "$T/before"
    upload 2
    rm "$STAGE/deploy/entry-carplay.service"
    job install 1 "1 rolled_back"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

# The unit loses power half way: no process and no /tmp are left.
test_interrupted_install_is_repaired() {
    tree > "$T/before"
    upload 1
    : > "$R/wait-copy"
    check [ "$(launch cut install 1)" = @@started ]
    wait_half_way
    kill -9 "$(cat "$LOCK/pid")" "$(cat "$R/waiting")"
    rm -rf "${R:?}/tmp"
    rm -f "$R/wait-copy"
    mkdir "$R/tmp"
    check [ -f "$BACKUP/manifest.txt" ]
    check_not [ -f "$BACKUP/uninstall.sh" ]
    upload 2
    check unit dryrun.sh JOB_ACTION=install JOB_KEEP=1
    job install 1 "0 installed"
    installed_is_staged
    upload 2
    job uninstall 0 "0 removed"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

test_removal() {
    tree > "$T/before"
    upload 1
    job install 1 "0 installed"
    user_settings
    upload 1
    check unit dryrun.sh JOB_ACTION=uninstall JOB_KEEP=0
    job uninstall 0 "0 removed"
    no_private_copies
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

# An installation that lost its record, with a carplay.conf of the user.
test_removal_without_manifest() {
    tree > "$T/before"
    upload 1
    job install 1 "0 installed"
    user_settings
    rm -rf "${BACKUP:?}"
    upload 1
    job uninstall 0 "0 removed"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

test_manifest_with_restore_lines() {
    # Old versions keep what they find as an original, with its mode.
    mkdir -p "$PLUGIN" "$DATA"
    echo found > "$PLUGIN/EntryCarPlay.xml"
    user_settings
    tree > "$T/before"
    upload 1
    sh "$STAGE/deploy/install.sh" --stage "$STAGE/install-root" --mode safe >/dev/null || fail install.sh
    check grep -q '^RESTORE 0644 opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay.xml$' "$BACKUP/manifest.txt"
    check grep -q '^RESTORE 0644 var/local/data/CarPlay/carplay.conf$' "$BACKUP/manifest.txt"
    # install.sh up to v0.2.10 can also copy an integrity.sig.
    echo sig > "$R/opt/carplay/integrity.sig"
    echo 'REMOVE opt/carplay/integrity.sig' >> "$BACKUP/manifest.txt"
    # A power cut can cut the last line off.
    printf 'REMOVE opt/carp' >> "$BACKUP/manifest.txt"
    check sh "$STAGE/uninstall.sh" --keep-data > "$T/log"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

# The power goes while uninstall.sh removes its records: the manifest goes first, so the rest does no harm.
test_records_without_manifest() {
    upload 1
    job install 1 "0 installed"
    upload 1
    cp -R "$BACKUP" "$T/backup"
    spy rm "-rf $BACKUP" "$BACKUP/manifest.txt"
    job uninstall 1 "0 removed"
    spy_saw_nothing rm
    rm "$T/backup/manifest.txt"
    cp -R "$T/backup" "$BACKUP"
    upload 2
    check unit dryrun.sh JOB_ACTION=install JOB_KEEP=1
    job install 1 "0 installed"
    installed_is_staged
}

refuses() {
    if sh "$STAGE/uninstall.sh" > "$T/log" 2>&1; then fail "accepted: $1"; fi
    check grep -q 'refused, nothing was changed: unexpected line' "$T/log"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

test_bad_manifest_line_is_refused() {
    upload 1
    job install 1 "0 installed"
    upload 1
    echo keep > "$R/usr/keep"
    cp "$BACKUP/manifest.txt" "$T/manifest"
    for line in 'REMOVE /usr/keep' 'REMOVE usr/keep' 'REMOVE opt/carplay/../../usr/keep' 'REMOVE ' REMOVE \
        'REMOVE opt/carplay/..' 'REMOVE opt/carplay/' 'REMOVE opt/carplay//carplayd' 'REMOVE opt/carplay/a/b' \
        'REMOVE etc/udev/rules.d/99-ipod.rules' 'REMOVE var/local/data/CarPlay/../x' ' REMOVE opt/carplay/x' \
        'RESTORE 0644 usr/keep' 'RESTORE 0644 ' 'RESTORE 4755 opt/carplay/carplayd' \
        'RESTORE opt/carplay/carplayd' 'DELETE opt/carplay/carplayd'; do
        { cat "$T/manifest"; echo "$line"; } > "$BACKUP/manifest.txt"
        tree > "$T/before"
        refuses "$line"
    done
    # The app finds out in the dry run, and the job changes nothing either.
    check_not unit dryrun.sh JOB_ACTION=uninstall JOB_KEEP=0 2>/dev/null
    job uninstall 0 "1 unchanged"
    cp "$T/manifest" "$BACKUP/manifest.txt"
    cp "$BACKUP/created_dirs.txt" "$T/dirs"
    for line in /usr usr opt/hmi/data/ro/Plugins/Bmw opt/.. '../x' ' opt'; do
        { cat "$T/dirs"; echo "$line"; } > "$BACKUP/created_dirs.txt"
        tree > "$T/before"
        refuses "$line"
    done
}

test_only_one_of_many_starters_gets_the_lock() {
    upload 1
    # The first round finds no lock, the second a stale one with a process id, the third one without.
    for round in free dead empty; do
        [ "$round" = free ] || mkdir "$LOCK"
        [ "$round" != dead ] || sh -c 'echo $$' > "$LOCK/pid"
        : > "$R/wait-copy"
        for n in 1 2 3 4 5 6; do
            launch "$round-$n" install 1 > "$T/out.$n" &
        done
        # Only the starters: the job is not a child of this shell.
        wait
        check [ "$(cat "$T"/out.* | grep -c '^@@started$')" = 1 ]
        check [ "$(cat "$T"/out.* | grep -c '^@@busy$')" = 5 ]
        wait_half_way
        check [ "$(ls "$LOCK")" = pid ]
        rm -f "$R/wait-copy" "$R/waiting"
        id=$(cat "$JOB/id")
        check [ "$(result "$id")" = "0 installed" ]
        check_not [ -e "$LOCK" ]
        check_not [ -e "$LOCK.take" ]
    done
}

test_a_starter_owns_the_lock() {
    upload 1
    mkdir "$LOCK"
    # A command of the app that holds the lock, as launch.sh does before the job runs.
    sh -c 'echo "$$" > "$1/pid"; : carplay-installer; while [ -d "$1" ]; do sleep 1; done' x "$LOCK" &
    while [ ! -s "$LOCK/pid" ]; do sleep 1; done
    check [ "$(launch late install 1)" = @@busy ]
    check [ "$(unit stage.sh)" = @@busy ]
    unit unstage.sh
    check [ -f "$STAGE/job.sh" ]
    rm -rf "${LOCK:?}"
    wait
}

# Two starters see the same stale lock, and the other one takes it over a moment before this one tries.
test_a_lock_taken_over_a_moment_ago_stays() {
    upload 1
    mkdir "$LOCK"
    sh -c 'echo $$' > "$LOCK/pid"
    sh -c 'echo "$$" > "$1"; : carplay-installer; while [ -d "$2" ]; do sleep 1; done' x "$T/other" "$LOCK" &
    while [ ! -s "$T/other" ]; do sleep 1; done
    cat > "$T/bin/mkdir" <<END
#!/bin/sh
if [ "\$*" = "$LOCK.take" ]; then
    cat "$T/other" > "$LOCK/pid"
    : > "$T/met"
fi
exec /bin/mkdir "\$@"
END
    chmod 755 "$T/bin/mkdir"
    answer=$(launch late install 1)
    if [ -e "$T/met" ]; then
        check [ "$answer" = @@busy ]
        check cmp "$T/other" "$LOCK/pid"
        check_not [ -e "$LOCK.take" ]
    else
        # A BusyBox that always uses its own mkdir.
        result late > /dev/null
    fi
    rm -rf "${LOCK:?}"
    wait
}

test_staging_folder_stays_while_a_job_runs() {
    upload 1
    : > "$R/wait-copy"
    check [ "$(launch long install 1)" = @@started ]
    wait_half_way
    check [ "$(unit stage.sh)" = @@busy ]
    unit unstage.sh
    check [ -f "$STAGE/deploy/install.sh" ]
    rm "$R/wait-copy"
    check [ "$(result long)" = "0 installed" ]
    unit unstage.sh
    check_not [ -e "$STAGE" ]
    check_not [ -e "$LOCK" ]
}

test_staging_folder_is_not_made_through_a_link() {
    mkdir "$T/elsewhere"
    echo keep > "$T/elsewhere/keep"
    ln -s "$T/elsewhere" "$STAGE"
    upload 1
    check_not [ -L "$STAGE" ]
    check [ "$(ls "$T/elsewhere")" = keep ]
}

test_damaged_job_does_not_start() {
    upload 1
    # The same length.
    sed 's/installation finished/installation finishes/' "$STAGE/job.sh" > "$T/job.sh"
    cp "$T/job.sh" "$STAGE/job.sh"
    tree > "$T/before"
    check [ "$(launch damaged install 1)" = @@failed ]
    check_not [ -e "$LOCK" ]
    check [ "$(result damaged)" = "- -" ]
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

test_unexpected_end_leaves_no_private_copies() {
    upload 1
    job install 1 "0 installed"
    user_settings
    upload 1
    # Ends in the middle of the copies for the way back, before the first change.
    sed 's/^save_rollback() {$/&\n    [ -f "$KEPT\/controller_pairings.tsv" ] \&\& exit 5/' \
        "$SCRIPTS/job.sh" > "$T/part"
    check grep -q 'exit 5' "$T/part"
    cat "$SCRIPTS/common.sh" "$T/part" > "$STAGE/job.sh"
    # shellcheck disable=SC2046
    set -- $(cksum < "$STAGE/job.sh")
    check [ "$(unit launch.sh JOB_ACTION=install JOB_KEEP=1 JOB_ID=early "JOB_CRC=$1" "JOB_SIZE=$2")" = @@started ]
    check [ "$(result early)" = "1 unknown" ]
    no_private_copies
}

upload_aa() {
    unit stage.sh > /dev/null || fail "staging folder"
    mkdir -p "$STAGE/opt/aa" "$STAGE/opt/hmi/data/ro/Plugins/EntryAad"
    for f in opt/aa/entry-aad opt/aa/aa-supervisor opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so \
        opt/hmi/data/ro/Plugins/EntryAad/EntryAad.xml; do
        echo "$f $1" > "$STAGE/$f"
    done
    cat "$SCRIPTS/common.sh" "$SCRIPTS/job.sh" > "$STAGE/job.sh"
}

test_android_auto() {
    tree > "$T/before"
    upload_aa 1
    job aa-install 0 "0 installed"
    echo old > "$R/opt/aa/old"
    mkdir -p "$R/var/local/data/AA"
    echo x > "$R/var/local/data/AA/update-pending"
    upload_aa 2
    job aa-install 0 "0 installed"
    check cmp "$STAGE/opt/aa/entry-aad" "$R/opt/aa/entry-aad"
    check [ -x "$R/opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so" ]
    check [ -f "$R/opt/aa/.installed-by-entryaad" ]
    check_not [ -e "$R/opt/aa/old" ]
    check_not [ -e "$R/var/local/data/AA/update-pending" ]
    upload_aa 2
    rm "$STAGE/opt/aa/aa-supervisor"
    job aa-install 0 "1 incomplete"
    upload_aa 2
    job aa-uninstall 0 "0 removed"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

make_unit
"test_$1"
echo "ok: $1"
