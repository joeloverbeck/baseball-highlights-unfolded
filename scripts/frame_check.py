"""Grade a smoke's frame check against retained captures before rerunning the smoke.

A changed check must accept the frames it targets and reject neighbouring frames,
such as the final Scorebook. Each capture is attributed to the commit that built its
evidence through that evidence's `source.txt`. A capture from an older desk layout
can mislead, so pass --since with the last commit that changed the layout.
"""

import argparse
import glob
import importlib
from pathlib import Path
import subprocess

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent


def load(name):
    """A check named `module.attribute`: one taking an image, or a dict of named checks."""
    module, _, attribute = name.rpartition(".")
    check = getattr(importlib.import_module(module), attribute)
    return check if isinstance(check, dict) else {attribute: check}


def evidence_commit(directory, seen=frozenset()):
    """The commit a run's `source.txt` names, following runs that reused another run's executable."""
    source = directory / "source.txt"
    if directory in seen or not source.is_file():
        return None
    text = source.read_text().strip()
    if text.startswith("commit "):
        return text.split()[1]
    for prefix, owner in (("supplied executable ", lambda path: path.parent),
                          ("executable retained in ", lambda path: path)):
        if text.startswith(prefix):
            return evidence_commit(owner(Path(text[len(prefix):])), seen | {directory})
    return None


def built_from(capture):
    return next((evidence_commit(directory) for directory in capture.parents
                 if (directory / "source.txt").is_file()), None)


def descends(commit, since):
    return subprocess.run(["git", "merge-base", "--is-ancestor", since, commit],
                          cwd=ROOT, capture_output=True).returncode == 0


def first_failure(checks, path):
    image = Image.open(path).convert("RGB")
    return next((name for name, check in checks.items() if not check(image)), None)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("check", help="module.attribute in scripts/, e.g. native_game_one.EXTRA_COMMITMENT_OPENED")
    parser.add_argument("--accept", action="append", default=[], metavar="GLOB",
                        help="captures the check must accept; repeat for more")
    parser.add_argument("--reject", action="append", default=[], metavar="GLOB",
                        help="neighbouring captures the check must reject; repeat for more")
    parser.add_argument("--since", metavar="COMMIT", help="skip captures built before this commit")
    args = parser.parse_args()
    if not args.accept and not args.reject:
        parser.error("give at least one --accept or --reject glob")
    checks = load(args.check)
    wrong = 0
    for expected, patterns in (("accept", args.accept), ("reject", args.reject)):
        graded = 0
        for pattern in patterns:
            for path in sorted(Path(match) for match in glob.glob(str(Path(pattern).expanduser()), recursive=True)):
                commit = built_from(path)
                if commit is None or (args.since and not descends(commit, args.since)):
                    print(f"skip     {path} (built from {commit or 'an unknown source'})")
                    continue
                failed = first_failure(checks, path)
                verdict = "accept" if failed is None else "reject"
                wrong += verdict != expected
                graded += 1
                label = "ok" if verdict == expected else "WRONG"
                print(f"{label:<8} {verdict} {path}" + (f" (failed: {failed})" if failed else ""))
        if patterns and not graded:
            print(f"WRONG    no capture to {expected} matched {', '.join(patterns)}")
            wrong += 1
    print(f"{'Frame check holds' if not wrong else f'{wrong} wrong verdicts'} for {args.check}.")
    raise SystemExit(1 if wrong else 0)


if __name__ == "__main__":
    main()
