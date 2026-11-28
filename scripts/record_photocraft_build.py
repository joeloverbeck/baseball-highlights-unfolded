"""Record the PhotoCraft executable used by a private crop batch."""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import sys


def record_build(output, command):
    found = shutil.which(command)
    if found is None:
        raise FileNotFoundError(f"Could not find the PhotoCraft executable {command}.")
    executable = Path(found).resolve()
    digest = sha256(executable.read_bytes()).hexdigest()
    version = subprocess.check_output([executable, "--version"], text=True).strip()
    if sha256(executable.read_bytes()).hexdigest() != digest:
        raise ValueError(f"PhotoCraft executable changed while recording its build: {executable}")
    record = json.dumps({
        "executable": str(executable),
        "version": version,
        "executable_sha256": digest,
    }, indent=2) + "\n"

    try:
        with output.open("x") as stream:
            stream.write(record)
    except FileExistsError:
        if output.read_text() != record:
            raise ValueError(f"{output} already records a different build. Use a new batch record.")
    return executable


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="Build record beside the private crop provenance")
    parser.add_argument("--executable", default="photocraft-cli", help="Executable used for the MCP batch")
    args = parser.parse_args()
    try:
        print(record_build(args.output, args.executable))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
