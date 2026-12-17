#!/bin/sh
# rpm: $1 = 1 (install) or 2 (upgrade); deb: $1 = configure
systemctl daemon-reload >/dev/null 2>&1 || :
# Pick up the D-Bus policy for io.github.amdcp.Daemon.
systemctl reload dbus.service >/dev/null 2>&1 || :
systemctl enable amdcp-daemon.service amdcp-resume.service >/dev/null 2>&1 || :
systemctl restart amdcp-daemon.service >/dev/null 2>&1 || :
exit 0
