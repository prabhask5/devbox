"""The skills devbox gives every agent (crates/devbox-core/vm/agents/skills): each says what it is
for, names only files it has, and its sweep never looks past this machine."""

import re
import subprocess
import unittest
from pathlib import Path

SKILLS = Path(__file__).resolve().parents[2] / "crates/devbox-core/vm/agents/skills"
SHIPPED = {"dev-stack", "qa-web", "qa-backend", "qa-cli", "qa-mobile"}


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


if __name__ == "__main__":
    unittest.main()
