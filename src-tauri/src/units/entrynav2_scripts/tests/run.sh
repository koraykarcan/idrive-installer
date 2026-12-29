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
# "nap" is for loops that look again and again for something that takes no time by itself. A SECOND has that many
# naps, so the limits of these loops are the same everywhere. Some systems can only sleep for whole seconds.
if sleep 0.1 2>/dev/null; then SECOND=10; _nap=0.1; else SECOND=1; _nap=1; fi
printf '#!/bin/sh\nexec sleep %s\n' "$_nap" > "$T/bin/nap"
chmod 755 "$T/bin/nap"
PATH=$T/bin:$PATH
export PATH SECOND

STAGE=$R/tmp/carplay-stage
JOB=$R/tmp/carplay-installer
LOCK=$R/tmp/carplay-installer.lock
DATA=$R/var/local/data/CarPlay
BACKUP=$DATA/.install-backup
PLUGIN=$R/opt/hmi/data/ro/Plugins/EntryCarPlay
RULE=$R/etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules

# What the app puts in front of every command. A Mac has no /proc: there lsof finds the open files. It looks only at
# the process group of this test, which nothing here leaves: all processes of a Mac take ten times as long.
cp "$SCRIPTS/common.sh" "$T/common.sh"
if [ ! -d /proc/self/fd ]; then
    GROUP=$(ps -o pgid= -p "$$" | tr -d ' ')
    export GROUP
    cat >> "$T/common.sh" <<'END'
find_pids() {
    pids=$(exec 9>&-; lsof -w -t -a -g "$GROUP" -- "$LOCK/pid" 2>/dev/null)
}
END
fi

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

# Runs a command again until it succeeds. What a killed command had started can need a moment to end.
soon() {
    _n=0
    until "$@"; do
        [ "$_n" -lt $((30 * SECOND)) ] || fail "not soon: $*"
        nap
        _n=$((_n + 1))
    done
}

# The number of the operation. Every upload starts a new one, as the app does.
OPERATION=0
ID=

# command_text SCRIPT [LINE...]: the text of a command for the unit, with the lines in front of the script.
command_text() {
    cat "$T/common.sh"
    echo "JOB_ID=$ID"
    _script=$1
    shift
    for _var in "$@"; do printf '%s\n' "$_var"; done
    cat "$SCRIPTS/$_script"
}

# unit SCRIPT [LINE...]
unit() {
    sh -c "$(command_text "$@")"
}

make_unit() {
    mkdir -p "$R/tmp" "$R/etc/systemd/system" "$R/etc/udev/rules.d" "$R/opt/hmi/data/ro/Plugins/Bmw" \
        "$R/var/local/data" "$R/usr"
    echo bmw > "$R/opt/hmi/data/ro/Plugins/Bmw/Bmw.xml"
    echo bmw > "$R/etc/udev/rules.d/99-ipod.rules"
}

new_stage() {
    OPERATION=$((OPERATION + 1))
    ID=operation-$OPERATION
    unit stage.sh > "$T/space" || fail "staging folder"
    check grep -q '^@@end$' "$T/space"
}

# send_job [PATTERN TEXT]: puts the job script into the staging folder, with TEXT after the line like PATTERN.
send_job() {
    cat "$T/common.sh" "$SCRIPTS/job.sh" > "$T/job.sh"
    if [ "$#" = 2 ]; then
        while IFS= read -r _line; do
            printf '%s\n' "$_line"
            # shellcheck disable=SC2254
            case "$_line" in $1) printf '%s\n' "$2" ;; esac
        done < "$T/job.sh" > "$T/changed.sh"
        check_not cmp -s "$T/job.sh" "$T/changed.sh"
        mv "$T/changed.sh" "$T/job.sh"
    fi
    cp "$T/job.sh" "$STAGE/job.sh"
}

# upload VERSION
upload() {
    new_stage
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
    send_job
}

# rehearse ACTION KEEP
rehearse() {
    check unit dryrun.sh "JOB_ACTION=$1" "JOB_KEEP=$2" > "$T/dry"
    check [ "$(sed -n '$p' "$T/dry")" = @@end ]
}

# launch_text ACTION KEEP [LINE...]: the text of the command that starts the job.
launch_text() {
    _action=$1
    _keep=$2
    shift 2
    # shellcheck disable=SC2046
    set -- "$@" $(cksum < "$T/job.sh" | sed 's/ /\
JOB_SIZE=/;s/^/JOB_CRC=/')
    command_text launch.sh "JOB_ACTION=$_action" "JOB_KEEP=$_keep" "$@"
}

# launch ACTION KEEP
launch() {
    sh -c "$(launch_text "$1" "$2")" 2>/dev/null
}

# Waits for the end of the job and prints "CODE STATE".
result() {
    _n=0
    while [ "$_n" -lt $((60 * SECOND)) ]; do
        unit poll.sh > "$T/poll"
        read -r _mark _run _code _state < "$T/poll"
        if [ "$_run" != running ]; then
            echo "$_code $_state"
            return
        fi
        nap
        _n=$((_n + 1))
    done
    echo "no end"
}

# job ACTION KEEP RESULT
job() {
    check [ "$(launch "$1" "$2")" = @@started ]
    _result=$(result)
    [ "$_result" = "$3" ] || fail "$1: '$_result' in place of '$3'"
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
        [ "$_n" -lt $((30 * SECOND)) ] || fail "install.sh did not start"
        nap
        _n=$((_n + 1))
    done
}

test_install() {
    upload 1
    check [ "$(ls -ld "$STAGE" | cut -c1-10)" = drwx------ ]
    rehearse install 1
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
    rehearse install 1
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
    : > "$R/wrong-copy"
    job install 1 "1 rolled_back"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

# The unit loses power half way: no process and no /tmp are left.
test_interrupted_install_is_repaired() {
    tree > "$T/before"
    upload 1
    : > "$R/wait-copy"
    check [ "$(launch install 1)" = @@started ]
    wait_half_way
    kill -9 "$(cat "$LOCK/pid")" "$(cat "$R/waiting")"
    rm -rf "${R:?}/tmp"
    rm -f "$R/wait-copy"
    mkdir "$R/tmp"
    check [ -f "$BACKUP/manifest.txt" ]
    check_not [ -f "$BACKUP/uninstall.sh" ]
    upload 2
    rehearse install 1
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
    rehearse uninstall 0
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
    rehearse install 1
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
    check_not unit dryrun.sh JOB_ACTION=uninstall JOB_KEEP=0 > "$T/dry" 2>/dev/null
    check_not grep -q '^@@end' "$T/dry"
    job uninstall 0 "1 unchanged"
    cp "$T/manifest" "$BACKUP/manifest.txt"
    cp "$BACKUP/created_dirs.txt" "$T/dirs"
    for line in /usr usr opt/hmi/data/ro/Plugins/Bmw opt/.. '../x' ' opt'; do
        { cat "$T/dirs"; echo "$line"; } > "$BACKUP/created_dirs.txt"
        tree > "$T/before"
        refuses "$line"
    done
}

# The unit or the release can lack the systemd unit and the udev rule. install.sh skips them then.
test_release_without_service_and_rule() {
    upload 1
    job install 1 "0 installed"
    upload 2
    rm "$STAGE/deploy/entry-carplay.service" "$STAGE/deploy/${RULE##*/}"
    job install 1 "0 installed"
    check_not [ -e "$RULE" ]
    rm -r "$R/etc/systemd"
    upload 1
    job install 1 "0 installed"
    check cmp "$STAGE/deploy/${RULE##*/}" "$RULE"
}

# The data folder can always be written. Links in it must not lead root to other files.
test_links_among_the_settings_lead_nowhere() {
    mkdir -p "$DATA" "$T/elsewhere"
    echo original > "$DATA/carplay.conf"
    echo secret > "$T/secret"
    upload 1
    # An installation with a RESTORE line, so that carplay.conf is written again after it is removed.
    sh "$STAGE/deploy/install.sh" --stage "$STAGE/install-root" --mode safe >/dev/null || fail install.sh
    user_settings
    echo stick > "$DATA/usb"
    ln -s "$T/secret" "$DATA/.carplay.conf.restore"
    echo "$T/elsewhere" > "$R/link-copy"
    upload 2
    job install 1 "0 installed"
    settings_are_kept
    check [ "$(cat "$T/secret")" = secret ]
    check_not [ -L "$DATA/usb" ]
    check [ "$(cat "$DATA/usb")" = stick ]
    check [ -z "$(ls "$T/elsewhere")" ]

    # A setting that is a link is not read: what it leads to is no setting, so there is no copy of it.
    rm "$DATA/usb"
    ln -s "$T/secret" "$DATA/usb"
    upload 1
    job install 1 "0 installed"
    [ -L "$DATA/usb" ] || check_not [ -e "$DATA/usb" ]
    check [ "$(cat "$T/secret")" = secret ]
}

test_backup_that_is_a_link_is_refused() {
    mkdir -p "$PLUGIN"
    echo found > "$PLUGIN/EntryCarPlay.xml"
    upload 1
    sh "$STAGE/deploy/install.sh" --stage "$STAGE/install-root" --mode safe >/dev/null || fail install.sh
    echo secret > "$T/EntryCarPlay.xml"
    _saved=$BACKUP/files/opt/hmi/data/ro/Plugins/EntryCarPlay
    for _kind in file folder missing; do
        case $_kind in
            file) rm "$_saved/EntryCarPlay.xml"; ln -s "$T/EntryCarPlay.xml" "$_saved/EntryCarPlay.xml" ;;
            folder) rm -r "$_saved"; ln -s "$T" "$_saved" ;;
            missing) rm "$_saved" ;;
        esac
        tree > "$T/before"
        if sh "$STAGE/uninstall.sh" > "$T/log" 2>&1; then fail "accepted: $_kind"; fi
        check grep -q 'refused, nothing was changed: no plain backup file' "$T/log"
        tree > "$T/after"
        check diff "$T/before" "$T/after"
    done
}

# With only REMOVE lines in the manifest no backup file is looked at.
test_data_folders_that_are_links_are_refused() {
    upload 1
    job install 1 "0 installed"
    user_settings
    check_not grep -q '^RESTORE' "$BACKUP/manifest.txt"
    for _folder in "$BACKUP" "$DATA"; do
        mv "$_folder" "$T/elsewhere"
        ln -s "$T/elsewhere" "$_folder"
        tree > "$T/before"
        (R=$T/elsewhere; tree) > "$T/before-there"
        upload 2
        for _keep in '' --keep-data; do
            # shellcheck disable=SC2086
            if sh "$STAGE/uninstall.sh" $_keep > "$T/log" 2>&1; then fail "accepted: $_folder"; fi
            check grep -q "refused, nothing was changed: $_folder is a link" "$T/log"
        done
        check_not unit dryrun.sh JOB_ACTION=uninstall JOB_KEEP=0 > "$T/dry" 2>/dev/null
        check_not grep -q '^@@end' "$T/dry"
        job uninstall 0 "1 unchanged"
        # Before anything is copied from there.
        check [ "$(grep -v '^@@' "$JOB/log")" = "ERROR: refused, nothing was changed: $_folder is a link" ]
        upload 2
        job install 1 "1 unchanged"
        tree > "$T/after"
        (R=$T/elsewhere; tree) > "$T/after-there"
        check diff "$T/before" "$T/after"
        check diff "$T/before-there" "$T/after-there"
        rm "$_folder"
        mv "$T/elsewhere" "$_folder"
    done
    upload 1
    job uninstall 0 "0 removed"

    # The first installation must not write there either.
    mkdir "$T/elsewhere"
    ln -s "$T/elsewhere" "$DATA"
    upload 1
    job install 1 "1 unchanged"
    check [ -z "$(ls -A "$T/elsewhere")" ]
    check_not [ -e "$R/opt/carplay" ]
}

# refused_install PATH WHAT: the job stops before its first change and names the path.
refused_install() {
    tree > "$T/before"
    upload 2
    job install 1 "1 unchanged"
    check grep -q "^ERROR: refused, nothing was changed: $1 $2\$" "$JOB/log"
    no_private_copies
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

# What install.sh writes to again when a backup folder has lost its manifest.
test_a_backup_folder_with_links_inside_is_refused() {
    upload 1
    job install 1 "0 installed"
    cp -R "$BACKUP" "$T/backup"
    mkdir "$T/elsewhere"
    echo keep > "$T/elsewhere/keep"
    for _name in manifest.txt created_dirs.txt uninstall.sh files files/opt/hmi pipe; do
        rm -rf "${BACKUP:?}"
        cp -R "$T/backup" "$BACKUP"
        rm "$BACKUP/manifest.txt"
        mkdir -p "$BACKUP/files/opt"
        _what='is a link'
        case $_name in
            pipe) _name=manifest.txt; _what='is neither a file nor a folder'; mkfifo "$BACKUP/$_name" ;;
            files*) rm -rf "${BACKUP:?}/$_name"; ln -s "$T/elsewhere" "$BACKUP/$_name" ;;
            created_dirs.txt) rm "$BACKUP/$_name"; ln -s "$T/elsewhere/keep" "$BACKUP/$_name" ;;
            # These lead to a file that is not there yet.
            *) rm -f "$BACKUP/$_name"; ln -s "$T/elsewhere/new" "$BACKUP/$_name" ;;
        esac
        refused_install "$BACKUP/$_name" "$_what"
        check [ "$(ls "$T/elsewhere")" = keep ]
        check [ "$(cat "$T/elsewhere/keep")" = keep ]
    done
    # The backup of the user is still there.
    check cmp "$T/backup/uninstall.sh" "$BACKUP/uninstall.sh"

    # The same folder without a manifest is no problem.
    rm -rf "${BACKUP:?}"
    cp -R "$T/backup" "$BACKUP"
    rm "$BACKUP/manifest.txt"
    upload 2
    job install 1 "0 installed"
}

test_records_that_are_no_plain_files_are_refused() {
    upload 1
    job install 1 "0 installed"
    upload 1
    for _name in manifest.txt created_dirs.txt; do
        mv "$BACKUP/$_name" "$T/$_name"
        for _kind in link nowhere pipe; do
            _what='is a link'
            case $_kind in
                # With lines that would pass.
                link) ln -s "$T/$_name" "$BACKUP/$_name" ;;
                nowhere) ln -s "$T/nowhere" "$BACKUP/$_name" ;;
                pipe) mkfifo "$BACKUP/$_name"; _what='is neither a file nor a folder' ;;
            esac
            tree > "$T/before"
            if sh "$STAGE/uninstall.sh" > "$T/log" 2>&1; then fail "accepted: $_name $_kind"; fi
            check grep -q "refused, nothing was changed: $BACKUP/$_name $_what" "$T/log"
            tree > "$T/after"
            check diff "$T/before" "$T/after"
            rm "$BACKUP/$_name"
        done
        mv "$T/$_name" "$BACKUP/$_name"
    done
    job uninstall 0 "0 removed"
}

exists() {
    [ -e "$1" ] || [ -L "$1" ]
}

# Puts something that is no file at the name of carplay.conf.
odd_conf() {
    rm -rf "${DATA:?}/carplay.conf"
    _what='is a link'
    case $1 in
        # This one goes with the old version, and install.sh would make it again.
        installed) ln -s "$R/opt/carplay/carplayd" "$DATA/carplay.conf" ;;
        kept) echo wired=1 > "$T/kept"; ln -s "$T/kept" "$DATA/carplay.conf" ;;
        nowhere) ln -s "$T/nowhere" "$DATA/carplay.conf" ;;
        folder) mkdir "$DATA/carplay.conf"; _what='is a folder' ;;
        pipe) mkfifo "$DATA/carplay.conf"; _what='is neither a file nor a folder' ;;
    esac
}

test_a_carplay_conf_that_is_no_file_is_refused() {
    mkdir -p "$DATA"
    for _kind in kept nowhere folder pipe; do
        odd_conf "$_kind"
        refused_install "$DATA/carplay.conf" "$_what"
    done
    rm -rf "${DATA:?}/carplay.conf"
    upload 1
    job install 1 "0 installed"
    for _kind in installed kept nowhere folder pipe; do
        odd_conf "$_kind"
        refused_install "$DATA/carplay.conf" "$_what"
        check_not [ -e "$T/nowhere" ]
    done
    # Removing CarPlay does not need that file.
    for _kind in installed kept nowhere folder pipe; do
        odd_conf "$_kind"
        upload 1
        job uninstall 0 "0 removed"
        # A folder is not from install.sh, so it stays.
        case $_kind in
            folder) check [ -d "$DATA/carplay.conf" ] ;;
            *) check_not exists "$DATA/carplay.conf" ;;
        esac
        [ "$_kind" != kept ] || check [ "$(cat "$T/kept")" = wired=1 ]
        rm -rf "${DATA:?}"
        upload 1
        job install 1 "0 installed"
    done
}

# occupy KIND PATH: puts something of a wrong kind there, in place of what there is. Sets what the job says.
occupy() {
    rm -rf "${2:?}"
    mkdir -p "${2%/*}"
    case $1 in
        file) echo other > "$2"; _what='is not a folder' ;;
        folder) mkdir "$2"; _what='is a folder' ;;
        pipe) mkfifo "$2"; _what='is neither a file nor a folder' ;;
        link) echo keep > "$T/target"; ln -s "$T/target" "$2"; _what='is a link' ;;
        nowhere) ln -s "$T/nowhere" "$2"; _what='is a link' ;;
    esac
}

test_folders_at_the_names_of_files_do_not_stop_a_removal() {
    mkdir -p "$DATA"
    echo original > "$DATA/carplay.conf"
    upload 1
    # An installation with a RESTORE line.
    sh "$STAGE/deploy/install.sh" --stage "$STAGE/install-root" --mode safe >/dev/null || fail install.sh
    check grep -q '^RESTORE .*/carplay.conf$' "$BACKUP/manifest.txt"
    _service=$R/etc/systemd/system/entry-carplay.service
    set -- "$DATA/carplay.conf" "$DATA/usb" "$DATA/update-pending" "$RULE" "$_service" \
        "$R/run/entry-carplayd-usbcfg-hold" "$R/run/entry-carplayd-usbown"
    for _path in "$@"; do
        occupy folder "$_path"
        echo other > "$_path/keep"
    done
    upload 2
    rehearse uninstall 0
    job uninstall 0 "0 removed"
    for _path in "$@"; do
        check [ "$(cat "$_path/keep")" = other ]
    done
    check_not [ -e "$BACKUP" ]
    check_not [ -e "$R/opt/carplay" ]
    check_not [ -e "$PLUGIN" ]

    # Without the records.
    mkdir -p "$R/opt/carplay"
    echo old > "$R/opt/carplay/carplayd"
    upload 2
    job uninstall 0 "0 removed"
    check_not [ -e "$R/opt/carplay" ]
    for _path in "$RULE" "$_service"; do
        check [ "$(cat "$_path/keep")" = other ]
    done
}

test_a_folder_that_cannot_be_made_again_is_refused() {
    upload 1
    job install 1 "0 installed"
    mkdir -p "$BACKUP/files/etc/udev/rules.d"
    echo original > "$BACKUP/files/etc/udev/rules.d/${RULE##*/}"
    echo "RESTORE 0644 etc/udev/rules.d/${RULE##*/}" >> "$BACKUP/manifest.txt"
    occupy file "$R/etc/udev"
    tree > "$T/before"
    upload 2
    if sh "$STAGE/uninstall.sh" > "$T/log" 2>&1; then fail accepted; fi
    check grep -q "refused, nothing was changed: $R/etc/udev is not a folder" "$T/log"
    job uninstall 0 "1 unchanged"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
    rm "$R/etc/udev"
    upload 2
    job uninstall 0 "0 removed"
    check [ "$(cat "$RULE")" = original ]
}

# install.sh does not look, and would stop with half of the files changed.
test_wrong_kinds_at_the_names_of_the_installer_are_refused() {
    cat > "$T/installed" <<END
file var/local/data/CarPlay/.install-backup
folder opt/carplay/carplayd
folder ${RULE#"$R"/}
link var/local/data/CarPlay/carplay.conf.new
nowhere opt/carplay/carplayd
END
    cat "$T/installed" - > "$T/new" <<END
file var/local/data/CarPlay
file var/local/data/CarPlay/.install-backup/files
folder var/local/data/CarPlay/.install-backup/files/var/local/data/CarPlay/carplay.conf
folder var/local/data/CarPlay/.install-backup/manifest.txt
folder var/local/data/CarPlay/.install-backup/created_dirs.txt
folder var/local/data/CarPlay/.install-backup/uninstall.sh
file opt/carplay
folder opt/carplay/carplayd.new
folder opt/carplay/.installed-by-entrycarplay
file opt/hmi/data/ro/Plugins/EntryCarPlay
folder opt/hmi/data/ro/Plugins/EntryCarPlay/EntryCarPlay.xml
folder etc/systemd/system/entry-carplay.service
file etc/udev/rules.d
pipe ${RULE#"$R"/}
link opt/carplay/.installed-by-entrycarplay
nowhere opt/carplay/.installed-by-entrycarplay
END
    for _state in new installed; do
        [ "$_state" = new ] || { upload 1; job install 1 "0 installed"; }
        while read -r _kind _path <&3; do
            mv "$R" "$T/clean"
            cp -pR "$T/clean" "$R"
            occupy "$_kind" "$R/$_path"
            refused_install "$R/$_path" "$_what"
            [ "$_kind" != link ] || check [ "$(cat "$T/target")" = keep ]
            check_not [ -e "$T/nowhere" ]
            case $_path in
                */CarPlay|*/.install-backup)
                    # It is no reason to keep CarPlay.
                    upload 2
                    job uninstall 0 "0 removed"
                    check_not [ -e "$R/opt/carplay" ] ;;
            esac
            rm -rf "${R:?}"
            mv "$T/clean" "$R"
        done 3< "$T/$_state"
    done
}

# links_away PATH: moves what is there to another place, with a link to it in place.
links_away() {
    rm -rf "${T:?}/elsewhere"
    if [ -d "$R/$1" ]; then mv "$R/$1" "$T/elsewhere"; else mkdir "$T/elsewhere"; fi
    echo keep > "$T/elsewhere/keep"
    ln -s "$T/elsewhere" "$R/$1"
    (R=$T/elsewhere; tree) > "$T/before-there"
}

nothing_changed_there() {
    (R=$T/elsewhere; tree) > "$T/after-there"
    check diff "$T/before-there" "$T/after-there"
}

# The rollback copy would hold only the link, so nothing could bring back what is behind it.
test_package_folders_that_are_links_are_refused() {
    for _state in new installed; do
        [ "$_state" = new ] || { upload 1; job install 1 "0 installed"; }
        for _folder in opt/carplay opt/hmi/data/ro/Plugins/EntryCarPlay; do
            links_away "$_folder"
            refused_install "$R/$_folder" 'is a link'
            for _keep in 0 1; do
                upload 2
                job uninstall "$_keep" "1 unchanged"
                check grep -q "^ERROR: refused, nothing was changed: $R/$_folder is a link\$" "$JOB/log"
            done
            tree > "$T/after"
            check diff "$T/before" "$T/after"
            nothing_changed_there
            rm "$R/$_folder" "$T/elsewhere/keep"
            [ "$_state" = new ] || mv "$T/elsewhere" "$R/$_folder"
        done
    done
    upload 2
    job uninstall 0 "0 removed"
    check_not [ -e "$R/opt/carplay" ]
}

test_folders_on_the_way_may_be_links() {
    for _path in opt etc/udev; do
        mkdir -p "$R/usr/$_path"
        cp -pR "$R/$_path/." "$R/usr/$_path/"
        rm -r "${R:?}/$_path"
        ln -s "$R/usr/$_path" "$R/$_path"
    done
    tree > "$T/before"
    upload 1
    job install 1 "0 installed"
    upload 2
    job install 1 "0 installed"
    check cmp "$STAGE/install-root/opt/carplay/carplayd" "$R/usr/opt/carplay/carplayd"
    upload 2
    job uninstall 0 "0 removed"
    check [ -L "$R/opt" ]
    check [ -L "$R/etc/udev" ]
    # After an update the settings stay.
    rm -r "${DATA:?}"
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

# A new staging folder can be made, so nobody has the lock.
lock_is_free() {
    unit stage.sh > "$T/free" 2>/dev/null && grep -q '^@@end$' "$T/free"
}

# The number of a process that has ended.
dead_number() {
    sh -c 'echo $$'
}

# Each of six jobs waits until all have the lock file open, and again until all have looked for others.
jobs_meet_in_the_lock() {
    cat > "$T/meet" <<'END'
meet() {
    _meet=$R/tmp/meet$1
    : > "$_meet.$$"
    _tries=0
    while [ "$_tries" -lt $((20 * SECOND)) ]; do
        set -- "$_meet".*
        [ "$#" -lt 6 ] || return 0
        nap
        _tries=$((_tries + 1))
    done
}
END
    sed 's/^    exec 9>>.*$/&\
    meet 1/;s/^        look_at_lock$/&\
        meet 2/' "$T/job.sh" >> "$T/meet"
    check [ "$(grep -c '^ *meet [12]$' "$T/meet")" = 2 ]
    mv "$T/meet" "$T/job.sh"
    cp "$T/job.sh" "$STAGE/job.sh"
}

test_only_one_of_many_starters_gets_the_lock() {
    for round in new together used killed number empty; do
        case $round in
            killed) unit stage.sh 'rm() { kill -9 "$$"; }' > /dev/null 2>&1 ;;
            number) dead_number > "$LOCK/pid" ;;
            empty) : > "$LOCK/pid" ;;
        esac
        upload 1
        [ "$round" != new ] || rm -r "$LOCK"
        [ "$round" != together ] || jobs_meet_in_the_lock
        : > "$R/wait-copy"
        for n in 1 2 3 4 5 6; do
            launch install 1 > "$T/out.$n" &
        done
        # Only the starters: the job is not a child of this shell.
        wait
        check [ "$(cat "$T"/out.* | grep -c '^@@started$')" = 1 ]
        check [ "$(cat "$T"/out.* | grep -c '^@@busy$')" = 5 ]
        wait_half_way
        rm -f "$R/wait-copy" "$R/waiting"
        check [ "$(result)" = "0 installed" ]
    done
}

# What the EntryNav2-CarPlay app, which locks with a folder, can leave behind when it is killed.
test_old_locks_do_not_block() {
    for _kind in folder number empty; do
        rm -rf "${LOCK:?}"
        mkdir "$LOCK"
        case $_kind in
            number) dead_number > "$LOCK/pid" ;;
            empty) : > "$LOCK/pid" ;;
        esac
        check lock_is_free
    done
}

# The job of that app is known only by its number.
test_a_job_of_the_other_app_keeps_the_lock() {
    upload 1
    sh -c 'echo "$$" > "$1/pid"; : carplay-installer; while [ -d "$1" ]; do nap; done' x "$LOCK" &
    soon grep -q "^$!\$" "$LOCK/pid"
    check [ "$(launch install 1)" = @@busy ]
    check [ "$(unit stage.sh)" = @@busy ]
    unit unstage.sh
    check [ -f "$STAGE/job.sh" ]
    rm -rf "${LOCK:?}"
    wait
}

test_a_lock_that_cannot_work_is_refused() {
    upload 1
    # A shell that does not find itself among the processes would not find others either.
    check_not unit stage.sh 'find_pids() { pids=; }' > "$T/out" 2>&1
    check_not grep -q '^@@' "$T/out"
    check grep -q 'does not show who uses' "$T/out"
    check [ -f "$STAGE/job.sh" ]
    mkdir "$T/elsewhere"
    rm -r "$LOCK"
    ln -s "$T/elsewhere" "$LOCK"
    check_not lock_is_free
    check [ "$(launch install 1)" = @@failed ]
    check [ -z "$(ls "$T/elsewhere")" ]
    rm "$LOCK"
    mkdir "$LOCK"
    echo keep > "$T/elsewhere/keep"
    ln -s "$T/elsewhere/keep" "$LOCK/pid"
    check_not lock_is_free
    check [ "$(cat "$T/elsewhere/keep")" = keep ]
    rm -r "$LOCK"
    check lock_is_free
    check [ "$(ls -ld "$LOCK" | cut -c1-10)" = drwx------ ]
}

# No file can get a byte any more, as in a full /tmp. Folders and empty files can still be made.
NO_ROOM="trap '' XFSZ; ulimit -f 0"

test_a_lock_without_room_is_not_a_running_job() {
    for _round in empty number; do
        upload 1
        [ "$_round" = number ] || : > "$LOCK/pid"
        _out=$(unit stage.sh "$NO_ROOM" 2>&1) && fail "a lock without room"
        case "$_out" in
            *@@*) fail "$_out" ;;
            *'cannot be written. /tmp may be full.'*) ;;
            *) fail "$_out" ;;
        esac
        check [ "$(launch_text install 1 "$NO_ROOM" > "$T/command"; sh -c "$(cat "$T/command")" 2>/dev/null)" = @@failed ]
        check [ -f "$STAGE/job.sh" ]
        # This makes room again.
        unit unstage.sh "$NO_ROOM"
        check_not [ -e "$STAGE" ]
        check lock_is_free
    done

    # A job that runs keeps its folder, also if only its number tells that it is there.
    upload 1
    : > "$R/wait-copy"
    check [ "$(launch install 1)" = @@started ]
    wait_half_way
    check [ "$(unit stage.sh "$NO_ROOM")" = @@busy ]
    unit unstage.sh "$NO_ROOM"
    check [ -f "$STAGE/job.sh" ]
    check [ "$(unit stage.sh "$NO_ROOM" 'look_at_lock() { mine=1; holder=; }')" = @@busy ]
    unit unstage.sh "$NO_ROOM" 'look_at_lock() { mine=1; holder=; }'
    check [ -f "$STAGE/job.sh" ]
    rm "$R/wait-copy"
    check [ "$(result)" = "0 installed" ]

    # And while the folder is removed without a number in the lock, nobody else gets the lock.
    unit unstage.sh "$NO_ROOM" 'rm() { : > "$R/tmp/held"; while [ -e "$R/tmp/held" ]; do nap; done; }' &
    soon [ -e "$R/tmp/held" ]
    check [ ! -s "$LOCK/pid" ]
    check [ "$(unit stage.sh)" = @@busy ]
    rm "$R/tmp/held"
    wait
    check lock_is_free
}

# other_program: writes the number of a program that is no job into the lock.
other_program() {
    sh -c 'sleep 60 >/dev/null 2>&1 & echo "$!"' > "$LOCK/pid"
}

# The system can give the number of an old job to another program.
test_a_number_that_another_program_has_now() {
    new_stage
    # It ends after the first question for it.
    other_program
    cat > "$T/kill" <<'END'
kill "$@" || exit 1
kill -9 "$2"
_n=0
while [ "$_n" -lt $((10 * SECOND)) ] && kill -0 "$2"; do
    nap
    _n=$((_n + 1))
done
: > "$0.done"
END
    check [ "$(unit stage.sh "kill() { sh '$T/kill' \"\$@\"; }" | sed -n '$p')" = @@end ]
    check [ -e "$T/kill.done" ]
    other_program
    _other=$(cat "$LOCK/pid")
    # Nobody can tell what it is.
    check [ "$(unit stage.sh 'tr() { return 1; }')" = @@busy ]
    # A Mac cannot tell either.
    [ ! -r /proc/self/cmdline ] || check lock_is_free
    kill "$_other"
}

# die_at_every_line FILE FROM TO COMMAND: for every line of FILE between the lines like FROM and TO, runs
# COMMAND with a copy in $T/dead that is killed before this line.
die_at_every_line() {
    _at=0
    _places=0
    _on=
    while IFS= read -r _text <&3; do
        _at=$((_at + 1))
        # shellcheck disable=SC2254
        case "$_text" in
            $2) _on=1 ;;
            $3) _on= ;;
        esac
        [ -n "$_on" ] || continue
        case "$_text" in ''|'#'*) continue ;; esac
        {
            sed -n "1,$((_at - 1))p" "$1"
            echo 'kill -9 "$$"'
            sed -n "$_at,\$p" "$1"
        } > "$T/dead"
        # Not a place for a command, such as the first line in a "case".
        sh -n "$T/dead" 2>/dev/null || continue
        _places=$((_places + 1))
        "$4" || fail "killed before line $_at: $_text"
    done 3< "$1"
    echo "killed at $_places places"
    check [ "$_places" -gt 0 ]
}

command_dies() {
    sh -c "$(cat "$T/dead")" > "$T/out" 2>/dev/null
    soon lock_is_free
}

test_a_command_killed_in_the_lock_does_not_block() {
    command_text stage.sh > "$T/command"
    die_at_every_line "$T/command" 'find_pids() {' 'digest() {' command_dies
}

test_a_command_killed_later_does_not_block() {
    command_text stage.sh > "$T/command"
    die_at_every_line "$T/command" take_lock END command_dies
    command_text unstage.sh > "$T/command"
    die_at_every_line "$T/command" 'take_lock *' END command_dies
}

# launch.sh waits for the answer of the job. It must see that there will be none.
job_dies() {
    new_stage
    cp "$T/dead" "$T/job.sh"
    cp "$T/dead" "$STAGE/job.sh"
    case "$(launch nothing 1)" in
        # Killed after the answer, or not at all: some lines are for errors that do not happen here.
        @@started) check [ "$(result)" != "no end" ] ;;
        @@failed) ;;
        *) return 1 ;;
    esac
    soon lock_is_free
}

test_a_job_killed_at_its_start_does_not_block() {
    cat "$T/common.sh" "$SCRIPTS/job.sh" > "$T/whole"
    die_at_every_line "$T/whole" 'begin() {' 'main() {' job_dies
}

starter_dies() {
    new_stage
    echo "$ID" > "$T/id"
    send_job
    sh -c "$(cat "$T/dead")" > "$T/out" 2>/dev/null
    soon lock_is_free
}

test_a_starter_killed_at_any_line_does_not_block() {
    cat "$T/common.sh" "$SCRIPTS/job.sh" > "$T/job.sh"
    launch_text nothing 1 'JOB_ID=$(cat "$CARPLAY_ROOT/../id")' > "$T/command"
    die_at_every_line "$T/command" "trap '' HUP*" END starter_dies
}

# hold_job PATTERN: after this line the job writes its number to held-copy and waits for go-copy.
hold_job() {
    send_job "$1" 'echo "$$" > "$R/held-copy"; while [ ! -e "$R/go-copy" ]; do nap; done'
}

# Starts the job, waits until it stands still and kills the command that started it.
starter_is_killed() {
    rm -f "$R/held-copy" "$R/go-copy"
    sh -c "$(launch_text install 1)" > "$T/out" 2>&1 &
    _starter=$!
    soon [ -s "$R/held-copy" ]
    kill -9 "$_starter"
    wait "$_starter" 2>/dev/null
}

is_gone() {
    ! kill -0 "$1" 2>/dev/null
}

test_starter_killed_before_the_job_has_the_lock() {
    upload 1
    hold_job 'begin() {'
    starter_is_killed
    # Nobody else came: the job does its work, and nobody can disturb it.
    : > "$R/wait-copy"
    : > "$R/go-copy"
    wait_half_way
    check [ "$(unit stage.sh)" = @@busy ]
    check [ "$(launch install 1)" = @@busy ]
    unit unstage.sh
    rm "$R/wait-copy" "$R/waiting"
    check [ "$(result)" = "0 installed" ]
    installed_is_staged

    # The app gave up and removed the staging folder, or made it again: the job changes nothing.
    for _next in unstage upload; do
        upload 2
        _old=$ID
        hold_job 'begin() {'
        tree > "$T/before"
        starter_is_killed
        if [ "$_next" = unstage ]; then unit unstage.sh; else upload 3; fi
        : > "$R/go-copy"
        soon is_gone "$(cat "$R/held-copy")"
        check [ "$(unit poll.sh "JOB_ID=$_old")" = "@@job none - -" ]
        tree > "$T/after"
        check diff "$T/before" "$T/after"
    done
    job install 1 "0 installed"
    installed_is_staged
}

test_starter_killed_before_the_answer() {
    upload 1
    hold_job '*Moving the number lets*'
    starter_is_killed
    check [ "$(unit stage.sh)" = @@busy ]
    : > "$R/go-copy"
    soon [ -e "$JOB/id" ]
    check [ "$(result)" = "0 installed" ]
    installed_is_staged
    check lock_is_free
}

# A folder is for one job. A starter that comes late must not run it again.
test_a_staging_folder_is_used_once() {
    upload 1
    job install 1 "0 installed"
    check [ "$(launch install 1)" = @@failed ]
    check [ "$(result)" = "0 installed" ]
}

# install.sh goes on when only the job is killed. It still changes the unit, so the lock stays until it ends.
test_what_a_killed_job_leaves_running_keeps_the_lock() {
    upload 1
    : > "$R/wait-copy"
    check [ "$(launch install 1)" = @@started ]
    wait_half_way
    kill -9 "$(cat "$LOCK/pid")"
    soon is_gone "$(cat "$LOCK/pid")"
    check [ "$(unit stage.sh)" = @@busy ]
    check [ "$(unit poll.sh | sed 1q)" = "@@job running - -" ]
    rm "$R/wait-copy"
    check [ "$(result)" = "- -" ]
    upload 2
    job install 1 "0 installed"
    installed_is_staged
}

# The first look comes too early for what the killed job had started, and too late for the job itself.
test_a_job_killed_during_a_look_does_not_free_the_lock() {
    upload 1
    sh -c 'exec 9>>"$1/pid"; : > "$2"; while [ -d "$1" ]; do nap; done' x "$LOCK" "$T/open" &
    soon [ -e "$T/open" ]
    : > "$LOCK/pid"
    command_text stage.sh 'find_pids() {
    if [ -n "${looked:-}" ]; then find_all; else looked=1; pids=" $$"; fi
}' | sed '1,/^JOB_ID=/s/^find_pids() {$/find_all() {/' > "$T/command"
    check [ "$(sh -c "$(cat "$T/command")")" = @@busy ]
    check [ -f "$STAGE/job.sh" ]
    rm -rf "${LOCK:?}"
    wait
}

# systemd can stop all processes of the login. None of the job may ever be among them.
test_the_starter_leaves_the_login_group_first() {
    mkdir -p "$R/sys/fs/cgroup/systemd"
    : > "$R/sys/fs/cgroup/systemd/tasks"
    upload 1
    send_job "trap '' HUP*" 'cat "$R/sys/fs/cgroup/systemd/tasks" > "$R/tmp/seen"'
    job install 1 "0 installed"
    check grep -q '^[0-9][0-9]*$' "$R/tmp/seen"
}

test_staging_folder_stays_while_a_job_runs() {
    upload 1
    : > "$R/wait-copy"
    check [ "$(launch install 1)" = @@started ]
    wait_half_way
    check [ "$(unit stage.sh)" = @@busy ]
    unit unstage.sh
    check [ -f "$STAGE/deploy/install.sh" ]
    rm "$R/wait-copy"
    check [ "$(result)" = "0 installed" ]
    unit unstage.sh
    check_not [ -e "$STAGE" ]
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
    sed 's/installation finished/installation finishes/' "$T/job.sh" > "$STAGE/job.sh"
    tree > "$T/before"
    check [ "$(launch install 1)" = @@failed ]
    check [ "$(result)" = "- -" ]
    tree > "$T/after"
    check diff "$T/before" "$T/after"
}

test_unexpected_end_leaves_no_private_copies() {
    upload 1
    job install 1 "0 installed"
    user_settings
    upload 1
    # Ends in the middle of the copies for the way back, before the first change.
    send_job 'save_rollback() {' '[ -f "$KEPT/controller_pairings.tsv" ] && exit 5'
    job install 1 "1 unknown"
    no_private_copies
}

upload_aa() {
    new_stage
    mkdir -p "$STAGE/opt/aa" "$STAGE/opt/hmi/data/ro/Plugins/EntryAad"
    for f in opt/aa/entry-aad opt/aa/aa-supervisor opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so \
        opt/hmi/data/ro/Plugins/EntryAad/EntryAad.xml; do
        echo "$f $1" > "$STAGE/$f"
    done
    send_job
}

test_an_android_auto_data_folder_that_is_a_link_is_refused() {
    mkdir "$T/elsewhere"
    echo keep > "$T/elsewhere/update-pending"
    upload_aa 1
    job aa-install 0 "0 installed"
    for _kind in link nowhere pipe; do
        _what='is a link'
        case $_kind in
            link) ln -s "$T/elsewhere" "$R/var/local/data/AA" ;;
            nowhere) ln -s "$T/nowhere" "$R/var/local/data/AA" ;;
            pipe) mkfifo "$R/var/local/data/AA"; _what='is neither a file nor a folder' ;;
        esac
        tree > "$T/before"
        for _action in aa-install aa-uninstall; do
            upload_aa 2
            job "$_action" 0 "1 unchanged"
            check grep -q "^ERROR: refused, nothing was changed: $R/var/local/data/AA $_what\$" "$JOB/log"
            tree > "$T/after"
            check diff "$T/before" "$T/after"
            check [ "$(cat "$T/elsewhere/update-pending")" = keep ]
        done
        rm "$R/var/local/data/AA"
    done
}

test_android_auto_folders_that_are_links_are_refused() {
    for _state in new installed; do
        for _folder in opt/aa opt/hmi/data/ro/Plugins/EntryAad; do
            [ "$_state" = new ] || { upload_aa 1; job aa-install 0 "0 installed"; }
            links_away "$_folder"
            tree > "$T/before"
            upload_aa 2
            send_job 'root_rw() {' '    : > "$R/writable"'
            job aa-install 0 "1 unchanged"
            check grep -q "^ERROR: refused, nothing was changed: $R/$_folder is a link\$" "$JOB/log"
            tree > "$T/after"
            check diff "$T/before" "$T/after"
            nothing_changed_there
            # The removal takes the link away, and only that.
            upload_aa 2
            job aa-uninstall 0 "0 removed"
            check_not [ -L "$R/$_folder" ]
            nothing_changed_there
        done
    done
}

test_wrong_kinds_at_the_names_of_android_auto_are_refused() {
    upload_aa 1
    job aa-install 0 "0 installed"
    while read -r _kind _path <&3; do
        mv "$R" "$T/clean"
        cp -pR "$T/clean" "$R"
        occupy "$_kind" "$R/$_path"
        tree > "$T/before"
        upload_aa 2
        # `/` does not even become writable.
        send_job 'root_rw() {' '    : > "$R/writable"'
        job aa-install 0 "1 unchanged"
        check grep -q "^ERROR: refused, nothing was changed: $R/$_path $_what\$" "$JOB/log"
        tree > "$T/after"
        check diff "$T/before" "$T/after"
        check_not [ -e "$T/nowhere" ]
        # It can be removed.
        upload_aa 2
        job aa-uninstall 0 "0 removed"
        check_not [ -e "$R/$_path" ]
        rm -rf "${R:?}"
        mv "$T/clean" "$R"
    done 3<<'END'
file var/local/data/AA
folder var/local/data/AA/update-pending
file opt/aa
folder opt/aa/entry-aad
folder opt/aa/other
file opt/hmi/data/ro/Plugins/EntryAad
folder opt/hmi/data/ro/Plugins/EntryAad/libEntryAad.so
link opt/aa/.installed-by-entryaad
nowhere opt/hmi/data/ro/Plugins/EntryAad/.installed-by-entryaad
END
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
