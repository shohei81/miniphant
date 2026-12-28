"""The two computers of the story: a home folder and a hub for each, away from
those of whoever draws the pictures."""
import contextlib
import json
import os
import re
import shutil
import subprocess
import time
from pathlib import Path

import story

HERE = Path(__file__).resolve().parent
# A stand-in only says what its lines say.
TOOLS = {
    "npm": "#!/bin/sh\ncat <<'SAID'\n\n RUN  v4.1.2 ~/code/bookings\n\n" + story.ALL_PASS + "\n\nSAID\n",
    "zoxide": "#!/bin/sh\nls -d $HOME/code/*\n",
}
ZSHENV = 'export PATH="$HOME/bin:/usr/bin:/bin:/usr/sbin:/sbin"\n'
ZSHRC = r"""PATH="$HOME/bin:/usr/bin:/bin:/usr/sbin:/sbin"
unsetopt prompt_sp
branch() { git symbolic-ref --short HEAD 2>/dev/null; }
setopt prompt_subst
PROMPT=$'%F{blue}%~%f %F{8}$(branch)%f\n%F{magenta}❯%f '
"""


class Computer:
    def __init__(self, name, port, root, programs):
        self.name, self.port, self.home = name, port, root / name
        self.programs = programs
        # Where devices of other machines come in.
        self.door = port + 10
        self.hub = self.asking = None
        self.env = {
            "HOME": str(self.home), "USER": "ada", "LOGNAME": "ada", "SHELL": "/bin/zsh", "LANG": "en_US.UTF-8",
            "PATH": f"{self.home}/bin:/usr/bin:/bin:/usr/sbin:/sbin", "TMPDIR": os.environ.get("TMPDIR", "/tmp"),
            "MPHANT_HOME": str(self.home / ".mphant"), "MPHANT_LISTEN": f"127.0.0.1:{port}",
            # Nobody outside of this computer sees the hub, and no firewall asks about it.
            "MPHANT_NEARBY_PORT": "53531",
        }

    def furnish(self):
        """Its programs, its folders with their history, and what the agents know of their limits."""
        bin_ = self.home / "bin"
        bin_.mkdir(parents=True)
        for agent in ("claude", "codex"):
            # The hub knows an agent by the name of the script a shell runs.
            (bin_ / agent).write_text(f'#!/bin/bash\nexport MPHANT_STORY={os.environ.get("MPHANT_STORY", "")}\n'
                                      f'python3 "{HERE}/agent.py" {agent} "$@"\n')
            (bin_ / agent).chmod(0o755)
        for name, text in {**TOOLS, "hostname": f"#!/bin/sh\necho {self.name}\n"}.items():
            (bin_ / name).write_text(text)
            (bin_ / name).chmod(0o755)
        (self.home / ".zshenv").write_text(ZSHENV)
        (self.home / ".zshrc").write_text(ZSHRC)
        # Not the port the user's own hub has.
        (self.home / ".mphant").mkdir(mode=0o700)
        (self.home / ".mphant/peer-port").write_text(str(self.door))
        resets = lambda hours: time.strftime("%Y-%m-%dT%H:%M:%S+00:00", time.gmtime(time.time() + 3600 * hours))
        limits = {"five_hour": {"utilization": 58, "resets_at": resets(2)},
                  "seven_day": {"utilization": 34, "resets_at": resets(80)}}
        account = {"accountUuid": "ada", "organizationUuid": "ada", "organizationType": "claude_max"}
        (self.home / ".claude.json").write_text(json.dumps({"oauthAccount": account, "cachedUsageUtilization": {
            "accountUuid": "ada", "fetchedAtMs": int(time.time() * 1000), "utilization": limits}}))
        for folder, (then, now) in story.FOLDERS[self.name].items():
            place = self.home / "code" / folder
            self.write(place, then)
            for line in (["init", "-q", "-b", story.BRANCH.get(folder, "main")], ["add", "."],
                         ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "commit", "-qm", "First"]):
                subprocess.run(["git", *line], cwd=place, env=self.env, check=True)
            self.write(place, now)

    @staticmethod
    def write(place, files):
        for name, text in files.items():
            (place / name).parent.mkdir(parents=True, exist_ok=True)
            (place / name).write_text(text)

    def start(self):
        with open(self.home / "hub.log", "wb") as log:
            self.hub = subprocess.Popen([self.programs / "mphd"], env=self.env, cwd=self.home, stdin=subprocess.DEVNULL,
                                        stdout=log, stderr=log, start_new_session=True)
        wait(lambda: (self.home / ".mphant/listen").exists(), f"the hub of {self.name}")
        self.mph("login")

    def run(self, program, *arguments):
        done = subprocess.run([self.programs / program, *arguments], env=self.env, cwd=self.home, text=True,
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=60)
        if done.returncode:
            raise SystemExit(f"{program} {' '.join(arguments)}: {done.stdout}{done.stderr}")
        return done.stdout

    def mph(self, *arguments):
        return self.run("mph", *arguments)

    def play(self):
        """Starts the sessions and says in each what is said there."""
        for folder, agent, said in story.SESSIONS[self.name]:
            self.mph("new", *([agent] if agent else []), str(self.home / "code" / folder),
                     *(["--text", said] if said else []))
        titles = [story.TURNS[said].title if said in story.TURNS else story.CODEX
                  for *_, said in story.SESSIONS[self.name] if said]
        wait(lambda: all(title in self.mph("sessions") for title in titles), f"the sessions of {self.name}")

    def login(self, name):
        """What an app needs to be let in, as the Mac app gets it from its own hub."""
        return json.loads(self.run("mphd", "join", "--name", name, "--kind", "computer"))["login"]

    def invitation(self):
        """A link that lets one device in, as `mphd pair` prints it."""
        self.asking = subprocess.Popen([self.programs / "mphd", "pair"], env=self.env, cwd=self.home, text=True,
                                       stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        for line in self.asking.stdout:
            found = re.search(r"mphant://pair/\S+", line)
            if found:
                # Another program may have the one it was to take.
                self.door = int((self.home / ".mphant/peer-port").read_text())
                return found[0]
        raise SystemExit(f"{self.name} lets nobody in")

    def end(self):
        if self.asking:
            self.asking.terminate()
        if self.hub:
            subprocess.run([self.programs / "mphd", "terminals", "stop", "--yes"], env=self.env, cwd=self.home,
                           capture_output=True, timeout=30)
            self.hub.terminate()
            self.hub.wait(10)


def wait(until, what, seconds=30):
    end = time.monotonic() + seconds
    while not until():
        if time.monotonic() > end:
            raise SystemExit(f"{what}: not there after {seconds} s")
        time.sleep(0.2)


@contextlib.contextmanager
def computers(root, programs):
    """Both, at work, for as long as they are needed."""
    shutil.rmtree(root, ignore_errors=True)
    both = [Computer("mac-mini", 4931, root, programs), Computer("studio", 4932, root, programs)]
    try:
        for one in both:
            one.furnish()
            one.start()
        for one in both:
            one.play()
        yield both
    finally:
        for one in both:
            one.end()
