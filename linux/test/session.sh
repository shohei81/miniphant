#!/bin/sh
# A desktop session without a desktop, for running the app in a container:
# a session bus, an unlocked GNOME Keyring, the accessibility bus, a
# notification server that logs what it is sent, PulseAudio with a
# speaker and a microphone that are null sinks (the microphone hears a
# tone that swells and fades, like a voice), and Xvfb at twice the window's
# size, as a HiDPI screen. Source it:
#
#   . linux/test/session.sh
export HOME="${HOME:-/root}"
export XDG_RUNTIME_DIR=/tmp/run
export XDG_CONFIG_HOME=/tmp/home/config
export XDG_DATA_HOME=/tmp/home/data
export DISPLAY=:99
export GDK_BACKEND=x11
export GDK_SCALE=2
export GTK_A11Y=atspi
export NO_AT_BRIDGE=0
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
# Flatpaks installed with --user, where a volume can keep the runtimes.
export FLATPAK_USER_DIR="$HOME/.local/share/flatpak"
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
        --load="module-null-sink sink_name=speaker sink_properties=device.description=Speaker" \
        --load="module-null-sink sink_name=mic sink_properties=device.description=Microphone" 2>/dev/null
    pactl set-default-sink speaker
    pactl set-default-source mic.monitor
    python3 -c 'import math, struct, sys
rate = 24000
sys.stdout.buffer.write(b"".join(struct.pack("<h", int(6000 * math.sin(2 * math.pi * 220 * i / rate)
    * (0.5 + 0.5 * math.sin(2 * math.pi * 1.5 * i / rate)))) for i in range(rate * 4)))' >/tmp/voice.raw
    (while pacat --device=mic --format=s16le --rate=24000 --channels=1 /tmp/voice.raw; do :; done &)
    sleep 1
fi
