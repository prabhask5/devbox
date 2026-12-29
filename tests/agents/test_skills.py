"""The skills devbox gives every agent (crates/devbox-core/vm/agents/skills): each says what it is
for, names only files it has, and its sweep never looks past this machine."""

import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

SKILLS = Path(__file__).resolve().parents[2] / "crates/devbox-core/vm/agents/skills"
SHIPPED = {"dev-stack", "artifacts", "qa-web", "qa-backend", "qa-cli", "qa-mobile"}


class Skills(unittest.TestCase):
    def test_these_are_the_skills_and_each_has_a_name_and_description(self):
        skills = {d.name for d in SKILLS.iterdir() if d.is_dir()}
        self.assertEqual(skills, SHIPPED, "a new skill is embedded in devbox_core::agents::SKILLS too")
        for name in sorted(skills):
            with self.subTest(skill=name):
                text = (SKILLS / name / "SKILL.md").read_text()
                front = re.match(r"^---\n(.*?)\n---\n", text, re.S)
                self.assertIsNotNone(front, "SKILL.md starts with front matter")
                fields = dict(re.findall(r"^(\w+): (.+)$", front.group(1), re.M))
                self.assertEqual(fields.get("name"), name)
                self.assertGreater(len(fields.get("description", "")), 40)

    def test_files_a_skill_mentions_exist(self):
        for skill in SKILLS.iterdir():
            text = (skill / "SKILL.md").read_text()
            for rel in sorted(set(re.findall(r"`((?:templates|scripts)/[^`\s]+)`", text))):
                with self.subTest(skill=skill.name, file=rel):
                    self.assertTrue((skill / rel).is_file())

    def test_every_file_is_embedded_in_the_binary(self):
        source = (SKILLS.parents[2] / "src/agents.rs").read_text()
        for path in sorted(p for p in SKILLS.rglob("*") if p.is_file()):
            rel = path.relative_to(SKILLS.parent).as_posix()
            with self.subTest(file=rel):
                self.assertIn(f'"../vm/agents/{rel}"', source)

    def test_the_sweep_parses_and_stays_on_this_machine(self):
        sweep = str(SKILLS / "qa-web/scripts/sweep.mjs")
        subprocess.run(["node", "--check", sweep], check=True)
        for url in ("https://example.com", "http://localhost.example.com:3000"):
            with self.subTest(url=url):
                ran = subprocess.run(["node", sweep, url], capture_output=True, text=True)
                self.assertEqual(ran.returncode, 2)
                self.assertIn("is not this machine", ran.stderr)

    def test_android_goes_to_a_machine_in_a_session(self):
        with tempfile.TemporaryDirectory() as home:
            fake = Path(home) / "standards"
            fake.write_text(f"#!/bin/sh\nprintf '%s\\n' \"$@\" >{home}/asked\nprintf picture\n")
            fake.chmod(0o755)
            env = {"PATH": f"{home}:{os.environ['PATH']}", "HOME": home, "DEVREX_SESSION": "s1"}
            android = str(SKILLS / "qa-mobile/scripts/android.sh")
            waits = Path(home) / "devbox"  # which waits for the machine, and asks when that takes long
            waits.write_text(f"#!/bin/sh\necho \"$*\" >{home}/waits\n[ ! -e {home}/none ]\n")
            waits.chmod(0o755)
            subprocess.run(["bash", android, "adb", "shell", "input text 'a b'"], env=env, check=True)
            self.assertEqual((Path(home) / "waits").read_text(), "machine start --on github -- android.sh adb shell input text 'a b'\n")
            (Path(home) / "none").touch()
            self.assertEqual(subprocess.run(["bash", android, "start"], env=env, check=False).returncode, 3)
            (Path(home) / "none").unlink()
            asked = (Path(home) / "asked").read_text()
            self.assertTrue(asked.startswith("machine\nrun\n--no-files\n--\nenv\nANDROID_THERE=1\n"), asked[:80])
            self.assertTrue(asked.endswith("\nandroid.sh\nadb\nshell\ninput text 'a b'\n"), asked[-80:])
            self.assertIn(Path(android).read_text().strip(), asked)
            subprocess.run(["bash", android, "run", "./gradlew", "installDebug"], env=env, check=True)
            self.assertTrue((Path(home) / "asked").read_text().startswith("machine\nrun\n--\nenv\n"), "a build needs the repository")
            shot = Path(home) / "home.png"
            said = subprocess.run(["bash", android, "look", str(shot)], env=env, check=True, capture_output=True, text=True)
            self.assertEqual((said.stdout, shot.read_text()), (f"{shot}\n", "picture"))


if __name__ == "__main__":
    unittest.main()
