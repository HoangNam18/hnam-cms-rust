"""Check the title and required sections of a GitHub pull request."""

import json
import os
import re
import sys
from pathlib import Path


def errors_for(pr):
    if pr.get("draft") or pr["user"]["login"] == "dependabot[bot]":
        return []

    errors = []
    if not pr["title"].strip():
        errors.append("Add a descriptive PR title.")

    body = re.sub(r"<!--.*?-->", "", pr.get("body") or "", flags=re.DOTALL)
    sections = re.split(r"(?m)^ {0,3}#{1,6}[ \t]+([^\n]+)\n?", body)
    completed = {
        heading.strip().casefold()
        for heading, content in zip(sections[1::2], sections[2::2])
        if content.strip()
    }
    for heading in ("Summary", "Testing"):
        if heading.casefold() not in completed:
            errors.append(f"Fill in the {heading} section of the PR description.")
    return errors


def main():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
    errors = errors_for(event["pull_request"])
    for error in errors:
        print(f"::error::{error}")
    return bool(errors)


if __name__ == "__main__":
    sys.exit(main())
