#!/bin/sh
# Starts an input method in the session of session.sh, for typing Japanese
# with xdotool: fcitx5 with Anthy, switched on and off with Ctrl+space.
# Source it before starting the app.
export GTK_IM_MODULE=fcitx XMODIFIERS=@im=fcitx
if ! pgrep -x fcitx5 >/dev/null; then
    mkdir -p "$XDG_CONFIG_HOME/fcitx5"
    cat >"$XDG_CONFIG_HOME/fcitx5/profile" <<PROFILE
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=anthy

[Groups/0/Items/0]
Name=keyboard-us

[Groups/0/Items/1]
Name=anthy

[GroupOrder]
0=Default
PROFILE
    fcitx5 -d >/tmp/fcitx5.log 2>&1
    sleep 2
fi
