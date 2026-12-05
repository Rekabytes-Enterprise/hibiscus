"""Fetch a capped open-issue list once and retain its rows in task scratch."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def main():
    parser = argparse.ArgumentParser(prog="hibiscus_issues")
    parser.add_argument("repository")
    parser.add_argument("limit", type=int)
    parser.add_argument("scratch", type=Path)
    parser.add_argument("--refresh", action="store_true", help="Replace the saved snapshot after a successful query")
    args = parser.parse_args()
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", args.repository) or args.limit < 1:
        parser.error("Supply OWNER/REPO and a positive limit")
    if not args.scratch.is_absolute() or not args.scratch.is_dir():
        parser.error("Supply the existing absolute task scratch directory")
    cmd = ["gh", "issue", "list", "--repo", args.repository, "--state", "open",
           "--limit", str(args.limit), "--json", "number,title,url",
           "--jq", ".[] | [.number,.title,.url] | @tsv"]
    key = hashlib.sha256(args.repository.lower().encode()).hexdigest()[:20]
    path = args.scratch / f"issues-{key}-{args.limit}.tsv"
    pending = None
    try:
        if path.is_symlink():
            raise ValueError("Snapshot must be a regular file inside the task directory")
        if args.refresh or not path.exists():
            with tempfile.NamedTemporaryFile(dir=args.scratch, delete=False) as saved:
                pending = saved.name
                subprocess.run(cmd, stdout=saved, check=True, timeout=30)
            os.replace(pending, path)
            pending = None
        with path.open("rb") as saved:
            preview = saved.read(4096)
            clipped = bool(saved.read(1))
        if clipped:
            preview = preview.rpartition(b"\n")[0]
        print(preview.decode("utf-8", "replace").rstrip() or
              ("Rows exceed the preview limit." if clipped else "No open issues matched."))
        print("Read the saved rows for the report and verification:", path)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print("Issue lookup failed:", error, file=sys.stderr)
        return 1
    finally:
        if pending is not None:
            os.unlink(pending)
    return 0


if __name__ == "__main__":
    sys.exit(main())
