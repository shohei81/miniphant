#!/usr/bin/env python3
"""A stand-in for Grok's program that nobody is signed in to: what it says of
itself, and a sign-in with a code, which Return ends."""
import os
import sys

DONE = os.path.expanduser("~/.grok/signed-in")
args = sys.argv[1:]
known = os.path.exists(DONE)
if args == ["--version"]:
    print("grok 2.0.25 (d45bc0d81417) [unified]")
elif args == ["models"]:
    print("You are logged in with grok.com.\n\n* grok-6 (default)\n- grok-6-fast" if known
          else "You are not authenticated.")
elif args[:1] == ["whoami"]:
    print('{"isAuthenticated": %s}' % str(known).lower())
elif args[:1] == ["login"]:
    print("\nTo sign in, open this page in any browser:\n\n  \x1b[34mhttps://accounts.x.ai/device\x1b[0m\n\n"
          "and enter this code:\n\n  \x1b[1mFJRW-KTQM\x1b[0m\n\n\x1b[2mWaiting for you to sign in…\x1b[0m")
    input()
    os.makedirs(os.path.dirname(DONE), exist_ok=True)
    open(DONE, "w").close()
    print("Signed in.")
