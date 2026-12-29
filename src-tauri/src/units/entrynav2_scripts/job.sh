# From EntryNav2-CarPlay (https://github.com/oguzkarcan/EntryNav2-CarPlay), GPL-3.0. Changes: NOTICE.md.
# The only part that changes the head unit. It runs without the computer: launch.sh starts it, the
# app reads log, state and exit. It has the lock from before its first change until it and everything it
# started have ended. Everything is inside functions and the call is the last line, so an incomplete copy
# of this file does nothing.

# The end of the SSH connection must not stop the job. BusyBox sh switches the hang-up signal on again
# when it starts, even if its parent ignores it, so every new sh has to ignore it by itself.
trap '' HUP INT TERM

# Tests work in a temporary directory and must not touch the system partition.
root_rw() {
    [ -n "$R" ] || mount -o remount,rw /
}

root_ro() {
    [ -n "$R" ] || mount -o remount,ro /
}

run_script() {
    sh -c 'trap "" HUP; script=$1; shift; . "$script"' "$1" "$@"
}

# Settings and pairings. Logs and crash markers are not here: an old one must not come back.
SETTINGS="carplay.conf carplay.conf.bak usb autostart entry-direct vehicle identity.bin
controllers.bin accessory_ltpk.key controller_pairings.tsv lockdown_pairings.bin keep_logs
wireless_dongle car_speakers role_swap.disabled kombi-off enable-home-bar update-pubkey.hex
fast_restart.disabled app.disable killswitch oem_icon.png"

ROLL=$JOB/rollback
ROLL_LIST=$JOB/rollback.list
KEPT=$JOB/settings

finish() {
    trap - EXIT
    echo "$2" > "$JOB/state"
    sync
    echo "$1" > "$JOB/exit.tmp"
    mv "$JOB/exit.tmp" "$JOB/exit"
    exit "$1"
}

step() {
    echo "@@step $1 $2"
}

# Private copies (pairings) do not stay in /tmp longer than needed.
drop_copies() {
    rm -rf "$R/tmp/carplay-installer/rollback" "$R/tmp/carplay-installer/settings"
}

snapshot_settings() {
    (umask 077; mkdir "$KEPT") || return 1
    for n in $SETTINGS; do
        # A link could lead to any file of the unit.
        [ -f "$DATA/$n" ] && [ ! -L "$DATA/$n" ] || continue
        cp -p "$DATA/$n" "$KEPT/$n" || return 1
    done
    return 0
}

# uninstall.sh can put an old carplay.conf back, also with --keep-data (RESTORE lines).
restore_settings() {
    rs=0
    for n in $SETTINGS; do
        [ -f "$KEPT/$n" ] || continue
        same "$KEPT/$n" "$DATA/$n" && continue
        mkdir -p "$DATA"
        # cp writes through a link, and mv goes into a folder, also through a link to one.
        rm -rf "$R/var/local/data/CarPlay/.$n.restore"
        [ ! -L "$DATA/$n" ] || rm -f "$DATA/$n"
        if [ ! -d "$DATA/$n" ] && cp -p "$KEPT/$n" "$DATA/.$n.restore" &&
            mv -f "$DATA/.$n.restore" "$DATA/$n"; then
            echo "setting restored: $n"
        else
            echo "ERROR: could not restore the setting $n"
            rs=1
        fi
    done
    return $rs
}

roll_paths() {
    echo "$OPT_REL"
    echo "$PLUGIN_REL"
    echo "$SERVICE_REL"
    echo "$UDEV_REL"
    echo "$DATA_REL/.install-backup"
    for l in "$R"/etc/systemd/system/*.wants/entry-carplay.service; do
        [ -L "$l" ] && echo "${l#"$R"/}"
    done
    return 0
}

# Removes one of the paths above. The names are written out, so nothing else can ever be removed.
remove_ours() {
    case "$1" in
        opt/carplay)
            rm -rf "$R/opt/carplay" ;;
        opt/hmi/data/ro/Plugins/EntryCarPlay)
            rm -rf "$R/opt/hmi/data/ro/Plugins/EntryCarPlay" ;;
        var/local/data/CarPlay/.install-backup)
            # A manifest without its backup files would block the next uninstall.
            rm -f "$R/var/local/data/CarPlay/.install-backup/manifest.txt"
            rm -rf "$R/var/local/data/CarPlay/.install-backup" ;;
        etc/systemd/system/entry-carplay.service)
            rm -f "$R/etc/systemd/system/entry-carplay.service" ;;
        etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules)
            rm -f "$R/etc/udev/rules.d/99-ipod_entrycarplay-usbcfg.rules" ;;
        etc/systemd/system/*.wants/entry-carplay.service)
            rm -f "$R/$1" ;;
        *)
            return 1 ;;
    esac
}

exists() {
    [ -e "$1" ] || [ -L "$1" ]
}

save_rollback() {
    (umask 077; mkdir "$ROLL") || return 1
    : > "$ROLL_LIST"
    for p in $(roll_paths); do
        if exists "$R/$p"; then
            mkdir -p "$ROLL/${p%/*}" || return 1
            cp -pPR "$R/$p" "$ROLL/$p" || return 1
            echo "had $p" >> "$ROLL_LIST"
        else
            echo "new $p" >> "$ROLL_LIST"
        fi
    done
    return 0
}

# Same files with the same content.
same_tree() {
    if [ -L "$1" ]; then
        [ -L "$2" ]
        return
    fi
    if [ ! -d "$1" ]; then
        same "$1" "$2"
        return
    fi
    [ -d "$2" ] || return 1
    (cd "$1" && find . | sort) > "$JOB/tree1" || return 1
    (cd "$2" && find . | sort) > "$JOB/tree2" || return 1
    same "$JOB/tree1" "$JOB/tree2" || return 1
    while IFS= read -r f; do
        [ -f "$1/$f" ] || continue
        same "$1/$f" "$2/$f" || return 1
    done < "$JOB/tree1"
    return 0
}

path_is_as_before() {
    if [ "$1" = had ]; then
        same_tree "$ROLL/$2" "$R/$2"
    else
        ! exists "$R/$2"
    fi
}

is_as_before() {
    while read -r kind p; do
        path_is_as_before "$kind" "$p" || return 1
    done < "$ROLL_LIST"
    return 0
}

MARK=""
WENT_BACK=0
go_back() {
    root_rw || echo "WARNING: could not make / writable"
    # Remove everything that changed before the first copy: / may have no room for both versions. It also
    # must not be written over, because iDrive can have the plugin open.
    while read -r kind p; do
        path_is_as_before "$kind" "$p" || remove_ours "$p" || echo "ERROR: could not remove $p"
    done < "$ROLL_LIST"
    sync
    while read -r kind p; do
        [ "$kind" = had ] || continue
        # Still there: as before, or it could not be removed.
        exists "$R/$p" && continue
        mkdir -p "$R/${p%/*}"
        cp -pPR "$ROLL/$p" "$R/$p" || echo "ERROR: could not put back $p"
    done < "$ROLL_LIST"
    sync
    WENT_BACK=1
    if ! root_ro; then
        echo "WARNING: / stays writable until the restart"
        MARK=_writable
    fi
    if [ -z "$R" ] && command -v udevadm >/dev/null 2>&1; then
        udevadm control --reload-rules 2>/dev/null || :
    fi
}

# After a way back: is / still writable? iDrive can keep a removed plugin mapped, and then the
# remount fails until the restart. The app has to tell the user to restart before driving.
# go_back has asked already; without it (uninstall.sh removed a first installation) ask here.
check_writable() {
    if [ "$WENT_BACK" = 1 ] || root_ro 2>/dev/null; then
        return 0
    fi
    echo "WARNING: / stays writable until the restart"
    MARK=_writable
}

# Something went wrong after the copies were made: bring the unit back to where it was.
undo() {
    echo "ERROR: $1"
    step restore running
    if is_as_before && restore_settings; then
        echo "nothing was changed"
        drop_copies
        finish 1 unchanged
    fi
    if [ "$HAD_INSTALL" = 0 ] && [ -f "$BACKUP/manifest.txt" ]; then
        echo "removing the incomplete installation"
        run_script "$JOB/uninstall.sh" --keep-data
    fi
    is_as_before || go_back
    if restore_settings && is_as_before; then
        drop_copies
        check_writable
        if [ "$HAD_INSTALL" = 1 ]; then
            echo "the previous version is back"
            finish 1 "rolled_back$MARK"
        fi
        echo "the incomplete installation was removed"
        finish 1 "not_installed$MARK"
    fi
    echo "ERROR: the previous state could not be restored completely; copies are in $JOB"
    finish 1 partial
}

check_file() {
    if ! same "$1" "$2"; then
        echo "ERROR: not the same as in the package: $2"
        VERIFY=1
    fi
}

verify_install() {
    VERIFY=0
    root=$STAGE/install-root
    check_file "$root/$OPT_REL/carplayd" "$R/$OPT_REL/carplayd"
    if [ -f "$root/$OPT_REL/THIRD_PARTY_NOTICES.md" ]; then
        check_file "$root/$OPT_REL/THIRD_PARTY_NOTICES.md" "$R/$OPT_REL/THIRD_PARTY_NOTICES.md"
    fi
    for f in "$root/$PLUGIN_REL"/*; do
        [ -f "$f" ] && check_file "$f" "$R/$PLUGIN_REL/${f##*/}"
    done
    # install.sh skips what the release or the unit does not have.
    if [ -f "$STAGE/deploy/entry-carplay.service" ] && [ -d "$R/etc/systemd/system" ]; then
        check_file "$STAGE/deploy/entry-carplay.service" "$R/$SERVICE_REL"
    fi
    if [ -f "$STAGE/deploy/${UDEV_REL##*/}" ]; then
        check_file "$STAGE/deploy/${UDEV_REL##*/}" "$R/$UDEV_REL"
    fi
    check_file "$STAGE/deploy/uninstall.sh" "$BACKUP/uninstall.sh"
    [ -x "$R/$OPT_REL/carplayd" ] || VERIFY=1
    [ -f "$BACKUP/manifest.txt" ] || VERIFY=1
    for n in $SETTINGS; do
        [ -f "$KEPT/$n" ] && [ ! -f "$DATA/$n" ] && VERIFY=1
    done
    if [ -f "$KEPT/carplay.conf" ]; then
        check_file "$KEPT/carplay.conf" "$DATA/carplay.conf"
    fi
    return $VERIFY
}

refuse() {
    echo "ERROR: refused, nothing was changed: $1"
    finish 1 unchanged
}

# Root would read, write and remove in another place, or wait forever for a pipe.
check_plain() {
    [ ! -L "$1" ] || refuse "$1 is a link"
    [ ! -e "$1" ] || [ -f "$1" ] || [ -d "$1" ] || refuse "$1 is neither a file nor a folder"
}

# A folder, or nothing and room to make it.
check_folder() {
    cf=$1
    while [ "$cf" != "$R" ] && ! exists "$cf"; do
        cf=${cf%/*}
    done
    [ "$cf" = "$R" ] || [ -d "$cf" ] || refuse "$cf is not a folder"
}

# install.sh writes this file, next to it first, and can save the one that is there. No release and no
# document of it makes a link at these names. A folder on the way may be one, for example /opt.
check_file_name() {
    for cn in "$R/$1" "$R/$1.new" "$BACKUP/files/$1"; do
        check_plain "$cn"
        [ ! -d "$cn" ] || refuse "$cn is a folder"
        check_folder "${cn%/*}"
    done
}

# install.sh does not look at what is there, and would fail when half of the files are changed.
check_names() {
    for n in manifest.txt created_dirs.txt uninstall.sh; do
        [ ! -d "$BACKUP/$n" ] || refuse "$BACKUP/$n is a folder"
    done
    root=$STAGE/install-root
    for f in "$root/$OPT_REL"/* "$root/$PLUGIN_REL"/*; do
        check_file_name "${f#"$root"/}"
    done
    check_file_name "$OPT_REL/THIRD_PARTY_NOTICES.md"
    check_file_name "$OPT_REL/.installed-by-entrycarplay"
    check_file_name "$DATA_REL/carplay.conf"
    check_file_name "$UDEV_REL"
    # Without this folder install.sh skips the file.
    [ ! -d "$R/${SERVICE_REL%/*}" ] || check_file_name "$SERVICE_REL"
}

# prepare ACTION
prepare() {
    step backup running
    # The copy for the way back would hold only such a link, and not the files behind it.
    for p in "$DATA" "$BACKUP" "$R/$OPT_REL" "$R/$PLUGIN_REL"; do
        check_plain "$p"
    done
    # install.sh of every release makes only plain files and folders in there. It writes to all of the names
    # again if the manifest is missing. They differ, so look at each one: there are about 20.
    if [ -d "$BACKUP" ]; then
        (cd "$BACKUP" && find .) > "$JOB/tree1" || refuse "$BACKUP cannot be read"
        while IFS= read -r f; do
            check_plain "$BACKUP/${f#./}"
        done < "$JOB/tree1"
    fi
    [ "$1" != install ] || check_names
    HAD_INSTALL=0
    have_install && HAD_INSTALL=1
    if ! cp "$STAGE/uninstall.sh" "$JOB/uninstall.sh" || ! snapshot_settings || ! save_rollback; then
        echo "ERROR: could not copy the current files to /tmp; nothing was changed"
        drop_copies
        finish 1 unchanged
    fi
    step backup done
    CHANGING=1
}

do_install() {
    prepare install
    step install running
    if [ "$HAD_INSTALL" = 1 ]; then
        run_script "$JOB/uninstall.sh" --keep-data || undo "removing the old version failed"
    fi
    restore_settings || undo "the settings could not be restored"
    if [ -f "$DATA/carplay.conf" ]; then
        run_script "$STAGE/deploy/install.sh" --stage "$STAGE/install-root" --mode safe --keep-config ||
            undo "install.sh failed"
    else
        run_script "$STAGE/deploy/install.sh" --stage "$STAGE/install-root" --mode safe ||
            undo "install.sh failed"
    fi
    step install done
    step restore running
    restore_settings || undo "the settings could not be restored"
    step restore done
    step verify running
    verify_install || undo "the installed files are not correct"
    # An interrupted USB update must not continue over this installation.
    rm -f "$DATA/update-pending"
    drop_copies
    step verify done
    echo "installation finished"
    finish 0 installed
}

do_uninstall() {
    prepare uninstall
    step install running
    if [ "$1" = 1 ]; then
        run_script "$JOB/uninstall.sh" --keep-data || undo "uninstall.sh failed"
        restore_settings || undo "the settings could not be restored"
    else
        run_script "$JOB/uninstall.sh" || undo "uninstall.sh failed"
    fi
    step install done
    drop_copies
    echo "CarPlay was removed"
    finish 0 removed
}

AA_DIR=$R/opt/aa
AA_PLUGIN=$R/opt/hmi/data/ro/Plugins/EntryAad

# Android Auto has no scripts of its own for the head unit and no way back: a copy that failed is
# repaired by the next one.
aa_done() {
    sync
    root_ro 2>/dev/null || echo "WARNING: / stays writable until the restart"
    if [ "$1" != 0 ]; then
        echo "ERROR: Android Auto is not complete"
        finish 1 incomplete
    fi
}

aa_root_rw() {
    root_rw && return 0
    echo "ERROR: could not make / writable"
    finish 1 unchanged
}

do_aa_install() {
    step install running
    # rm, cp and touch below go through a link.
    for p in "$AA_PLUGIN" "$AA_DIR" "$R/var/local/data/AA"; do
        check_plain "$p"
        check_folder "$p"
    done
    check_plain "$AA_PLUGIN/.installed-by-entryaad"
    check_plain "$AA_DIR/.installed-by-entryaad"
    # rm would stop at a folder.
    for p in "$AA_PLUGIN"/* "$AA_DIR"/* "$R/var/local/data/AA/update-pending"; do
        [ ! -d "$p" ] || refuse "$p is a folder"
    done
    aa_root_rw
    mkdir -p "$AA_PLUGIN" "$AA_DIR" && rm -f "$AA_PLUGIN"/* "$AA_DIR"/* &&
        cp "$STAGE"/opt/hmi/data/ro/Plugins/EntryAad/* "$AA_PLUGIN/" && cp "$STAGE"/opt/aa/* "$AA_DIR/" &&
        chmod 755 "$AA_DIR/entry-aad" "$AA_DIR/aa-supervisor" "$AA_PLUGIN/libEntryAad.so" &&
        touch "$AA_DIR/.installed-by-entryaad" "$AA_PLUGIN/.installed-by-entryaad" &&
        rm -f "$R/var/local/data/AA/update-pending"
    aa_done $?
    step install done
    finish 0 installed
}

do_aa_uninstall() {
    step install running
    check_plain "$R/var/local/data/AA"
    aa_root_rw
    rm -rf "$R/opt/hmi/data/ro/Plugins/EntryAad" "$R/opt/aa"
    aa_done $?
    rm -rf "$R/var/local/data/AA"
    step install done
    finish 0 removed
}

# The script ended where it should not. The copies stay only if the unit was being changed: then they are
# the only way back.
CHANGING=0
ended_early() {
    [ "$CHANGING" = 1 ] || drop_copies
    finish 1 unknown
}

# Takes the lock and the staging folder with the number of this job, and answers launch.sh. Before this is
# done nothing has been changed on the unit.
begin() {
    # Nobody may be left to read the answer: the work goes on.
    trap '' PIPE
    take_lock
    case $? in
        0) ;;
        1) echo "@@busy"; exit 1 ;;
        *) exit 1 ;;
    esac
    # Another command can have had the lock since launch.sh started this one.
    if [ "$(cat "$STAGE/id" 2>/dev/null)" != "$1" ]; then
        echo "The staging folder is not the one of this job."
        exit 1
    fi
    rm -rf "$R/tmp/carplay-installer"
    # Moving the number lets the folder be used only once, and tells poll.sh that this job runs.
    (umask 077; mkdir "$JOB" && : > "$JOB/log") && mv "$STAGE/id" "$JOB/id" || exit 1
    echo "@@started"
    exec >"$JOB/log" 2>&1
    trap - PIPE
}

main() {
    begin "$3"
    trap ended_early EXIT
    case "$1" in
        install) do_install ;;
        uninstall) do_uninstall "$2" ;;
        aa-install) do_aa_install ;;
        aa-uninstall) do_aa_uninstall ;;
    esac
}

main "$@"
