"""Build and locate the ordinary Ubuntu game."""

import json
from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]


def build():
    command = [
        "cargo", "build", "--locked", "--bin", "baseball-highlights-unfolded",
        "--message-format=json-render-diagnostics",
    ]
    executable = None
    with subprocess.Popen(command, cwd=ROOT, stdout=subprocess.PIPE, text=True) as cargo:
        for line in cargo.stdout:
            message = json.loads(line)
            if message["reason"] == "compiler-message":
                diagnostic = message["message"]["rendered"]
                if diagnostic:
                    print(diagnostic, file=sys.stderr, end="")
            if (message["reason"] == "compiler-artifact"
                    and message["target"]["name"] == "baseball-highlights-unfolded"):
                executable = message["executable"]
        if cargo.wait() or executable is None:
            raise RuntimeError("Cargo failed to build the ordinary Ubuntu game")
    return executable
