import subprocess
import sys

from . import arch, checks, mobile, release, scope, version


def main(args):
    match args:
        case ["scope"]:
            scope.run()
        case ["arch"]:
            arch.run()
        case ["version"]:
            print(version.workspace_version())
        case ["version", "check"] | ["version", "check", "--strict"]:
            version.check(strict=len(args) == 3)
        case ["version", "sync"] | ["version", "sync", _]:
            version.sync(*args[2:])
        case ["preview-version", target]:
            version.preview(target)
        case ["build-number", *rest]:
            print(version.build_number(rest))
        case ["preview-plan", *rest]:
            release.preview_plan(rest)
        case ["manifest", *rest]:
            release.manifest(rest)
        case ["release-notes", *rest]:
            release.release_notes(rest)
        case ["preview-tags"]:
            release.print_tags()
        case ["stale-previews", "--current-tag", tag]:
            release.print_stale(tag)
        case ["pre-push"]:
            checks.pre_push()
        case [
            ("desktop" | "mobile" | "tui" | "web" | "bench") as group,
            ("fmt" | "clippy") as mode,
        ]:
            checks.check(group, mode)
        case ["mobile", *rest]:
            mobile.run(rest)
        case _:
            raise ValueError(
                "Usage: scripts/ci scope | arch | version [check [--strict] | sync [VERSION]] | preview-version VERSION | build-number PLATFORM ... | preview-plan ... | manifest ... | release-notes ... | preview-tags | stale-previews --current-tag TAG | {desktop|mobile|tui|web|bench} {fmt|clippy} | pre-push"
            )


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except subprocess.CalledProcessError as error:
        sys.exit(f'Error: "{error.cmd[0]}" failed (exit status: {error.returncode})')
    except (OSError, ValueError, TypeError, RuntimeError) as error:
        sys.exit(f"Error: {error}")
