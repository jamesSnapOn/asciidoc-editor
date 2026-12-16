#!/usr/bin/env python3
"""Run one local editor build or test suite at background priority."""

import argparse
import fcntl
import os
from pathlib import Path
import shutil
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["test", "build"])
    args = parser.parse_args()
    os.chdir(Path(__file__).resolve().parents[1])
    Path("target").mkdir(exist_ok=True)
    with open("target/quiet-build.lock", "a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            parser.error("Another quiet build is already running. No job was queued.")
        env = dict(os.environ, CARGO_BUILD_JOBS="1", RUST_TEST_THREADS="1",
                   RAYON_NUM_THREADS="1", TOKIO_WORKER_THREADS="1")
        if args.action == "test":
            command = ["cargo", "test", "--offline", "--locked", "--lib", "--quiet"]
        else:
            trunk = shutil.which("trunk") or "target/local-tools/trunk"
            # Trunk requires a boolean even when the shell sets NO_COLOR=1.
            env["NO_COLOR"] = "true"
            # Retain development assertions, but avoid the very large wasm
            # debug/name sections that also inflate wasm-bindgen memory use.
            env["CARGO_PROFILE_DEV_DEBUG"] = "0"
            env["CARGO_PROFILE_DEV_STRIP"] = "symbols"
            command = [trunk, "build", "--offline", "--locked", "--dist", "target/preview"]
        command = ["nice", "-n", "15", *command]
        if sys.platform == "darwin":
            # Utility QoS yields to interactive work without applying the
            # per-file I/O throttling of the background disk policy.
            command = ["taskpolicy", "-c", "utility", *command]
        return subprocess.call(command, env=env, pass_fds=(lock.fileno(),))


if __name__ == "__main__":
    sys.exit(main())
