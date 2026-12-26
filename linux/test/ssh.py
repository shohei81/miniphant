#!/usr/bin/env python3
"""Stands in for `ssh` in test/scene.sh: every host is the machine "gpu-01" of
test/hub.sh, on this computer. It lets nobody in who was not asked for a
password once, in a terminal, as a real one does with a control socket."""
import os
import socket
import sys
import threading

SIGNED = "/tmp/gpu-01/signed-in"
TAKES = "oFW"  # Options with a value of their own.

args = sys.argv[1:]
options, forward = [], None
while args and args[0].startswith("-"):
    flag = args.pop(0)
    if flag == "--":
        break
    if flag[1] in TAKES:
        value = args.pop(0)
        options.append(value)
        if flag == "-W":
            forward = value
host, remote = args[0], " ".join(args[1:])

if not os.path.exists(SIGNED):
    if "BatchMode=yes" in options:
        sys.exit(print(f"ann@{host}: Permission denied (publickey,password).",
                       file=sys.stderr) or 255)
    input(f"ann@{host}'s password: ")
    open(SIGNED, "w").close()

if forward:
    address, port = forward.rsplit(":", 1)
    far = socket.create_connection((address.strip("[]"), int(port)))

    def back():
        while data := far.recv(65536):
            os.write(1, data)
        os._exit(0)

    threading.Thread(target=back, daemon=True).start()
    while data := os.read(0, 65536):
        far.sendall(data)
else:
    os.environ.update(
        HOME="/tmp/gpu-01", MPHANT_HOME="/tmp/gpu-01/.mphant", MPHANT_LISTEN="127.0.0.1:4850",
        PATH=f"/tmp/gpu-01/bin:{os.environ['PATH']}")
    os.execvp("sh", ["sh", "-c", remote])
