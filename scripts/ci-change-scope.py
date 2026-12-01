"""Route only known, non-executable Markdown changes to lightweight CI."""
import argparse
from collections import Counter
import posixpath
import re
import subprocess
from urllib.parse import unquote, urlsplit


def git(*args):
    return subprocess.check_output(["git", *args])


def is_document(path):
    return path in {"README.md", "COMMIT_CONVENTION.md", "AGENTS.md", "CLAUDE.md"} or (
        path.endswith(".md")
        and path.startswith(("docs/", ".engineering/"))
        and not path.startswith("docs/releases/")
    )


def documents_only(before, after):
    for ref in (before, after):
        if not re.fullmatch(r"[0-9a-f]{40}", ref) or ref == "0" * 40:
            return []
    raw = git("diff", "--raw", "--no-renames", "-z", before, after, "--")
    paths = []
    if not raw:
        return paths
    records = raw[:-1].split(b"\0")
    for header, name in zip(records[::2], records[1::2], strict=True):
        old_mode, new_mode, _, _, status = header.decode("ascii").removeprefix(":").split()
        path = name.decode("utf-8")
        if (
            status not in {"A", "M", "D"}
            or not {old_mode, new_mode} <= {"000000", "100644"}
            or not is_document(path)
        ):
            return []
        paths.append((status, path))
    return paths


def links(markdown):
    """Common inline and reference destinations, outside fenced/code spans."""
    fence = None
    for line in markdown.splitlines():
        marker = re.match(r"^ {0,3}(`{3,}|~{3,})(.*)$", line)
        if fence:
            if marker and marker[1][0] == fence[0] and len(marker[1]) >= len(fence) and not marker[2].strip():
                fence = None
            continue
        if marker:
            fence = marker[1]
            continue
        line = re.sub(r"(`+)[^`]+\1", "", line)
        destinations = re.findall(r"\]\(\s*(<[^>]+>|[^\s()]+)(?:\s+[\"'][^\"']*[\"'])?\s*\)", line)
        reference = re.match(r"^ {0,3}\[[^\]]+\]:\s*(<[^>]+>|\S+)", line)
        yield from (value.strip("<>") for value in destinations)
        if reference:
            yield reference[1].strip("<>")


def missing_links(before, after, paths):
    for status, path in paths:
        if status == "D":
            continue
        old = Counter(links(git("show", f"{before}:{path}").decode("utf-8"))) if status == "M" else Counter()
        new = Counter(links(git("show", f"{after}:{path}").decode("utf-8")))
        for link in new - old:
            target = urlsplit(link)
            if target.scheme or target.netloc or target.path.startswith("/") or not target.path:
                continue
            resolved = posixpath.normpath(posixpath.join(posixpath.dirname(path), unquote(target.path)))
            if resolved == ".":
                continue
            result = subprocess.run(
                ["git", "cat-file", "-e", f"{after}:{resolved}"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            if result.returncode:
                yield f"{path}: missing repository link target: {link}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--event", required=True)
    parser.add_argument("--before", required=True)
    parser.add_argument("--after", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--validate-docs", action="store_true")
    args = parser.parse_args()
    paths = []
    if args.event in {"pull_request", "push"}:
        try:
            # On pull_request GitHub checks out its test merge commit. Its
            # first parent must be the event's base, not any later branch tip.
            if args.event != "pull_request" or (
                re.fullmatch(r"[0-9a-f]{40}", args.after)
                and git("rev-parse", f"{args.after}^1").decode("ascii").strip() == args.before
            ):
                paths = documents_only(args.before, args.after)
        except (subprocess.CalledProcessError, UnicodeError, ValueError):
            print("Could not prove the range is documentation-only; running normal CI.")
    with open(args.output, "a", encoding="utf-8") as output:
        output.write(f"scope={'docs' if paths else 'full'}\n")
    if paths and args.validate_docs:
        # Markdown permits intentional trailing spaces for hard line breaks.
        subprocess.run(
            ["git", "-c", "core.whitespace=-blank-at-eol,blank-at-eof,space-before-tab", "diff", "--check", args.before, args.after, "--"],
            check=True,
        )
        errors = list(missing_links(args.before, args.after, paths))
        if errors:
            raise SystemExit("\n".join(errors))
        print(f"Documentation-only change: checked whitespace and added relative file links ({len(paths)} paths).")


if __name__ == "__main__":
    main()
