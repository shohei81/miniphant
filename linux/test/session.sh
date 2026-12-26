#!/bin/sh
# A desktop session without a desktop, for running the app in a container:
# a session bus, an unlocked GNOME Keyring, the accessibility bus, a
# notification server that logs what it is sent, PulseAudio with a speaker
# that is a null sink, and Xvfb at twice the window's size, as a HiDPI
# screen. Source it:
#
#   . linux/test/session.sh
export HOME=/tmp/home
export XDG_RUNTIME_DIR=/tmp/run
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_DATA_HOME="$HOME/.local/share"
export DISPLAY=:99
export GDK_BACKEND=x11
export GDK_SCALE=2
export GTK_A11Y=atspi
export NO_AT_BRIDGE=0
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
export LANG=C.UTF-8
# Machines nearby are looked for on this one only.
export MPHANT_NEARBY_PORT=53530
export LIBGL_ALWAYS_SOFTWARE=1
# Flatpaks installed with --user, where a volume can keep the runtimes.
export FLATPAK_USER_DIR="${FLATPAK_USER_DIR:-/root/.local/share/flatpak}"
mkdir -p "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/gtk-4.0" "$XDG_DATA_HOME"
chmod 700 "$XDG_RUNTIME_DIR"
if [ ! -S "$XDG_RUNTIME_DIR/bus" ]; then
    dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --fork --nopidfile
    printf 'container-login' | gnome-keyring-daemon --unlock --components=secrets --daemonize >/dev/null
    Xvfb "$DISPLAY" -screen 0 2560x1640x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &
    python3 /src/linux/test/notifications.py serve >/tmp/notifications.log 2>&1 &
    # The desktop's font, as GNOME sets it.
    printf '[Settings]\ngtk-font-name=Cantarell 11\ngtk-hint-font-metrics=true\n' >"$XDG_CONFIG_HOME/gtk-4.0/settings.ini"
    # For the Flatpak: notifications through GTK's portal backend, which
    # hands them to the server above, and secrets through GNOME Keyring.
    mkdir -p "$XDG_CONFIG_HOME/xdg-desktop-portal"
    printf '[preferred]\ndefault=gtk\norg.freedesktop.impl.portal.Secret=gnome-keyring\n' \
        >"$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf"
    pulseaudio --daemonize --exit-idle-time=-1 -n --load=module-native-protocol-unix \
        --load="module-null-sink sink_name=speaker sink_properties=device.description=Speaker" 2>/dev/null
    pactl set-default-sink speaker
    sleep 1
fi
