"""Check the resource policy without invoking a compiler or Trunk."""

import contextlib
import fcntl
import io
import os
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "tools" / "quiet-build.py"
main = runpy.run_path(str(SCRIPT))["main"]


class QuietBuild(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        self.root = Path(directory.name)
        context = patch.dict(main.__globals__, {"__file__": str(self.root / "tools" / SCRIPT.name)})
        context.start()
        self.addCleanup(context.stop)

    def test_refuses_to_queue_a_second_job(self):
        (self.root / "target").mkdir(exist_ok=True)
        with (self.root / "target/quiet-build.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with patch.object(sys, "argv", [str(SCRIPT), "build"]), \
                 patch("subprocess.call") as invoke, contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as stopped:
                    main()
                self.assertEqual(stopped.exception.code, 2)
                invoke.assert_not_called()

    def test_one_low_priority_job_even_under_parallel_shell_settings(self):
        limits = ["CARGO_BUILD_JOBS", "RUST_TEST_THREADS", "RAYON_NUM_THREADS", "TOKIO_WORKER_THREADS"]
        for action in ("build", "test"):
            with self.subTest(action=action), patch.object(sys, "argv", [str(SCRIPT), action]), \
                 patch.object(sys, "platform", "darwin"), patch.dict(os.environ, dict.fromkeys(limits, "8")), \
                 patch("subprocess.call", return_value=7) as invoke:
                self.assertEqual(main(), 7)
                invoke.assert_called_once()
                command = invoke.call_args.args[0]
                self.assertEqual(command[:6], ["taskpolicy", "-c", "utility", "nice", "-n", "15"])
                self.assertIn("--offline", command)
                self.assertIn("--locked", command)
                self.assertNotIn("serve", command)
                env = invoke.call_args.kwargs["env"]
                self.assertEqual({name: env[name] for name in limits}, dict.fromkeys(limits, "1"))
                if action == "build":
                    self.assertEqual(env["CARGO_PROFILE_DEV_DEBUG"], "0")
                    self.assertEqual(env["CARGO_PROFILE_DEV_STRIP"], "symbols")
