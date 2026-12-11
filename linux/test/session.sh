#!/bin/sh
# A desktop session without a desktop, for running the app in a container:
# a session bus, an unlocked GNOME Keyring, the accessibility bus, a
# notification server that logs what it is sent, and Xvfb
# at twice the window's size, as a HiDPI screen. Source it:
#
#   . linux/test/session.sh
export HOME=${HOME:-/root}
export XDG_RUNTIME_DIR=/tmp/run
export XDG_CONFIG_HOME=/tmp/home/config
export XDG_DATA_HOME=/tmp/home/data
export DISPLAY=:99
export GDK_BACKEND=x11
export GDK_SCALE=2
export GTK_A11Y=atspi
export NO_AT_BRIDGE=0
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
mkdir -p "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/gtk-4.0" "$XDG_DATA_HOME"
chmod 700 "$XDG_RUNTIME_DIR"
if [ ! -S "$XDG_RUNTIME_DIR/bus" ]; then
    dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --fork --nopidfile
    printf 'container-login' | gnome-keyring-daemon --unlock --components=secrets --daemonize >/dev/null
    Xvfb "$DISPLAY" -screen 0 2560x1640x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &
    python3 /src/linux/test/notifications.py serve >/tmp/notifications.log 2>&1 &
    # The desktop's font, as GNOME sets it.
    printf '[Settings]\ngtk-font-name=Cantarell 11\ngtk-hint-font-metrics=true\n' >"$XDG_CONFIG_HOME/gtk-4.0/settings.ini"
    sleep 1
fi
