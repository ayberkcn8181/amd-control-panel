#!/bin/sh
# rpm: $1 = 0 on removal, 1 on upgrade; deb: $1 = remove | upgrade | ...
case "$1" in
    0|remove|purge)
        systemctl disable --now amdcp-daemon.service amdcp-resume.service >/dev/null 2>&1 || : ;;
esac
exit 0
