# From EntryNav2-CarPlay (https://github.com/oguzkarcan/EntryNav2-CarPlay), GPL-3.0. Changes: NOTICE.md.
# install.sh refuses to run, even as a preview, while a manifest exists.
if have_install; then
    if [ "$JOB_KEEP" = 1 ]; then
        sh "$STAGE/uninstall.sh" --keep-data --dry-run </dev/null || exit 1
    else
        sh "$STAGE/uninstall.sh" --dry-run </dev/null || exit 1
    fi
fi
if [ "$JOB_ACTION" = install ] && [ ! -f "$BACKUP/manifest.txt" ]; then
    sh "$STAGE/deploy/install.sh" --stage "$STAGE/install-root" --mode safe --dry-run </dev/null || exit 1
fi
# Without this line the test did not come to its end.
echo "@@end"
exit 0
