"""`qa` (crates/devbox-core/vm/agents/qa, the command devbox puts in every VM): what it starts is ready when it says so, and nothing of
it is left when it was stopped, ran out of time, failed, or lost its keeper."""

import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.request
from pathlib import Path

QA = Path(__file__).resolve().parents[2] / "crates/devbox-core/vm/agents/qa"


class Qa(unittest.TestCase):
    def setUp(self):
        self.home = Path(tempfile.mkdtemp()).resolve()
        self.repo = self.home / "repo"
        self.repo.mkdir()
        subprocess.run(["git", "init", "-q", self.repo], check=True)
        self.env = {**os.environ, "HOME": str(self.home), "XDG_STATE_HOME": str(self.home / "state")}
        self.env.pop("DEVBOX_SESSION", None)
        self.addCleanup(shutil.rmtree, self.home, ignore_errors=True)
        self.addCleanup(self.qa, "clean", "--all")
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        self.url = f"http://127.0.0.1:{self.port}/"

    def qa(self, *args, cwd=None):
        return subprocess.run([sys.executable, QA, *args], cwd=cwd or self.repo, env=self.env, capture_output=True, text=True, timeout=60)

    def server(self, *options):
        """A server behind a shell, as `pnpm dev` is: stopping only the shell would leave it."""
        command = f"python3 -m http.server {self.port} --bind 127.0.0.1 & wait"
        return self.qa("start", "web", "--url", self.url, "--needs", "1", *options, "--", "sh", "-c", command)

    def up(self):
        try:
            urllib.request.urlopen(self.url, timeout=2).close()
            return True
        except OSError:
            return False

    def gone(self):
        until = time.monotonic() + 15
        while time.monotonic() < until:
            if not self.up() and not list((self.home / "state/qa").glob("*")):
                return True
            time.sleep(0.2)
        return False

    def test_a_server_is_up_when_start_returns_and_clean_leaves_nothing(self):
        started = self.server()
        self.assertEqual(started.returncode, 0, started.stderr)
        self.assertTrue(self.up())
        self.assertIn("web: ", self.qa("status").stdout)
        self.assertIn("runs already", self.server().stderr)
        (self.repo / ".qa").mkdir(exist_ok=True)
        # Another repository's clean does not touch it.
        other = self.home / "other"
        other.mkdir()
        self.qa("clean", cwd=other)
        self.assertTrue(self.up())
        self.assertEqual(self.qa("clean").returncode, 0)
        self.assertTrue(self.gone())
        self.assertEqual([p.name for p in (self.repo / ".qa").iterdir()], ["log.json"], "what was tried stays, for the pull request")

    def test_what_was_tried_is_written_down(self):
        self.qa("tried", "signed in on a phone", "--result", "works")
        self.qa("tried", "the same in the dark")
        self.assertEqual(json.loads((self.repo / ".qa/log.json").read_text()), [{"what": "signed in on a phone", "result": "works"}, {"what": "the same in the dark"}])

    def test_what_it_starts_in_a_terminal_is_written_down_as_that_terminal_s(self):
        # devbox's cleanup stops and removes it once the terminal's session is over.
        self.env["DEVBOX_SESSION"] = "01a26005-0000-7000-8000-000000000001"
        started = self.server()
        self.assertEqual(started.returncode, 0, started.stderr)
        about = json.loads(next((self.home / "state/qa").glob("*/about.json")).read_text())
        self.assertEqual(about["terminal"], "01a26005-0000-7000-8000-000000000001")

    def devbox(self):
        """A session of DevRex, whose `devbox` writes down what it was asked and runs a command as a machine would."""
        there = self.home / "bin"
        there.mkdir()
        (there / "devbox").write_text(
            "#!/bin/bash\nprintf '%s\\n' \"$*\" >>\"$HOME/asked\"\n"
            'case "$2" in where) echo github ;; run) while [ "$1" != -- ]; do shift; done; shift; exec bash -c "$*" ;; esac\n'
        )
        (there / "devbox").chmod(0o755)
        self.env |= {"DEVREX_SESSION": "s1", "PATH": f"{there}:{os.environ['PATH']}"}
        return lambda: (self.home / "asked").read_text().splitlines()

    def test_a_command_goes_where_it_fits(self):
        done = self.qa("run", "--", "echo here && exit 3")
        self.assertEqual((done.returncode, done.stdout), (3, "here\n"))
        self.assertIn("for a session of DevRex", self.qa("run", "--on", "github", "--", "true").stderr)
        asked = self.devbox()
        self.assertEqual(self.qa("run", "--", "echo", "far away").stdout, "far away\n")
        self.qa("run", "--on", "mac", "--", "true")
        self.assertEqual(asked(), ["machine run -- echo far away", "machine run --on mac -- true"])

    def test_a_stack_that_is_too_much_for_devbox_goes_to_a_machine_with_its_end(self):
        asked = self.devbox()
        up = f"setsid python3 -m http.server {self.port} --bind 127.0.0.1 >/dev/null 2>&1 & echo $! >pid"
        down = "kill $(cat pid) && rm pid && echo undone >undone"
        done = self.qa("start", "web", "--url", self.url, "--needs", "1", "--stop", down, "--", up)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertTrue(self.up())
        self.qa("clean")
        self.assertTrue(self.gone())
        self.assertEqual((self.repo / "undone").read_text(), "undone\n")
        self.assertTrue(asked()[0].startswith("machine where -- setsid"))
        self.assertEqual(asked()[-1], f"machine run --on github -- {down}")

    def test_pages_are_photographed_in_both_engines_and_shown(self):
        asked = self.devbox()
        script = self.home / ".claude/skills/qa-web/scripts/sweep.mjs"
        script.parent.mkdir(parents=True)
        script.write_text("console.log(process.argv.slice(2).join(' '))")
        self.assertIn("say which address", self.qa("shots", "/settings").stderr)
        self.server("--on", "devbox")
        done = self.qa("shots", "/settings", "--state", "in.json")
        self.assertEqual(done.returncode, 0, done.stderr)
        out = [f"{self.url} /settings --out {self.repo}/.qa/{engine} --state in.json{more}" for engine, more in (("chromium", ""), ("webkit", " --webkit"))]
        self.assertEqual(done.stdout.splitlines()[:2], out)
        self.assertEqual(asked(), [f"show --sweep {self.repo}/.qa/{engine}/report.json" for engine in ("chromium", "webkit")])

    def test_it_stops_by_itself_when_the_time_is_up(self):
        self.assertEqual(self.server("--for", "3s").returncode, 0)
        self.assertTrue(self.gone())

    def test_a_stack_stays_after_its_command_and_is_undone(self):
        begun = self.qa("start", "stack", "--needs", "1", "--stop", "echo down >> calls", "--", "sh", "-c", "echo up >> calls")
        self.assertEqual(begun.returncode, 0, begun.stderr)
        self.assertEqual((self.repo / "calls").read_text(), "up\n")
        self.qa("stop", "stack")
        self.assertEqual((self.repo / "calls").read_text(), "up\ndown\n")

    def test_a_command_that_fails_says_why_and_is_undone(self):
        begun = self.qa("start", "stack", "--needs", "1", "--stop", "echo down >> calls", "--", "sh", "-c", "echo no such image; exit 3")
        self.assertEqual(begun.returncode, 1)
        self.assertIn("no such image", begun.stderr)
        self.assertEqual((self.repo / "calls").read_text(), "down\n")
        self.assertTrue(self.gone())

    def test_what_lost_its_keeper_is_found_and_stopped(self):
        self.assertEqual(self.server("--stop", "").returncode, 0)
        about = json.loads(next((self.home / "state/qa").glob("*/about.json")).read_text())
        os.kill(about["keeper"], signal.SIGKILL)
        time.sleep(0.5)
        self.assertTrue(self.up())
        self.assertIn("left over", self.qa("status").stdout)
        self.qa("clean")
        self.assertTrue(self.gone())

    def test_it_refuses_without_the_memory_and_on_a_port_in_use(self):
        refused = self.qa("start", "big", "--needs", "99999999", "--", "sleep", "60")
        self.assertIn("MB is free", refused.stderr)
        self.assertEqual(self.server().returncode, 0)
        taken = self.qa("start", "again", "--url", self.url, "--needs", "1", "--", "sleep", "60")
        self.assertIn("something else answers", taken.stderr)


if __name__ == "__main__":
    unittest.main()
