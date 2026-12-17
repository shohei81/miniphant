#!/usr/bin/python3
# For flatpak-x86_64.sh: bwrap without flatpak's seccomp filter, whose x86_64
# rules kill the arm64 system calls of qemu-x86_64, the emulator that runs
# x86_64 programs in an arm64 machine's Docker.
import os, sys
args = sys.argv[1:]
out = []
i = 0
while i < len(args):
    if args[i] == "--args":
        fd = int(args[i + 1])
        with os.fdopen(fd, "rb") as f:
            data = f.read()
        args[i + 2:i + 2] = [a.decode() for a in data.split(b"\0")[:-1]]
        i += 2
        continue
    if args[i] == "--seccomp":
        i += 2
        continue
    if args[i] == "--":
        out.extend(args[i:])
        break
    out.append(args[i])
    i += 1
os.execv("/usr/bin/bwrap", ["bwrap"] + out)
