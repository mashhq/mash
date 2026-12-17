"""Exercise the native Ansible task with a harmless stand-in controller."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


class AnsibleTests(unittest.TestCase):
    def test_native_task_passes_exact_artifacts_and_records_failure(self):
        ansible = Path(sys.executable).with_name("ansible-playbook")
        if not ansible.is_file():
            self.skipTest(
                "run with the locked deployment interpreter for Ansible acceptance"
            )
        task = (
            Path(__file__).resolve().parents[1] / "playbooks/tasks/native-rollout.yml"
        )
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "deployment").mkdir()
            job = root / "job"
            job.mkdir()
            script = root / "deployment/native_rollout.py"
            script.write_text(
                "import pathlib,sys\npathlib.Path(sys.argv[2] + '.captured').write_bytes(pathlib.Path(sys.argv[1]).read_bytes())\n"
            )
            playbook = root / "test.yml"
            # JSON is a YAML subset, so no additional serialization dependency.
            variables = {
                "mash_job_directory": str(job),
                "mash_repository": str(root),
                "mash_platform": "linux",
                "mash_native_rollout": {
                    "service": "/synthetic/service",
                    "launch": "/synthetic/mash",
                },
                "mash_artifacts": {
                    "linux": {
                        "mash": "/artifacts/mash",
                        "mash_server": "/artifacts/mash-server",
                    }
                },
            }
            playbook.write_text(
                json.dumps(
                    [
                        {
                            "hosts": "localhost",
                            "gather_facts": False,
                            "vars": variables,
                            "tasks": [
                                {
                                    "ansible.builtin.set_fact": {
                                        "mash_revision": {"stdout": "b" * 40}
                                    }
                                },
                                {"ansible.builtin.include_tasks": str(task)},
                            ],
                        }
                    ]
                )
            )
            arguments = [str(ansible), "-i", "localhost,", "-c", "local", str(playbook)]
            result = subprocess.run(
                arguments, capture_output=True, timeout=60, check=False
            )
            self.assertEqual(result.returncode, 0, result.stdout.decode())
            captured = json.loads((job / "localhost.native.captured").read_bytes())
            self.assertEqual(captured["revision"], "b" * 40)
            self.assertEqual(captured["artifact_server"], "/artifacts/mash-server")
            script.write_text("raise SystemExit(7)\n")
            result = subprocess.run(
                arguments, capture_output=True, timeout=60, check=False
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(
                json.loads((job / "localhost.json").read_bytes())["state"], "failed"
            )
