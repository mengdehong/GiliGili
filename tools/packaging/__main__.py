import sys
from pathlib import Path
from zipfile import BadZipFile


def main(args):
    match args:
        case ["aur", *rest]:
            from . import aur

            aur.run(rest)
        case ["bundle", *rest]:
            from . import bundle

            bundle.run(rest)
        case ["build-libmpv", directory]:
            from . import mpv

            mpv.build(Path(directory))
        case ["prepare-libmpv"]:
            from . import mpv

            print(mpv.development_library())
        case ["pack-frontend", binary, target]:
            from . import interpolation

            interpolation.pack_frontend(Path(binary), Path(target))
        case ["pack-rife", binary, source, target]:
            from . import interpolation

            interpolation.pack(Path(binary), Path(source), Path(target))
        case ["store"]:
            from . import store

            store.run()
        case ["stage", repository, branch, commit, destination, *rest] if (
            len(rest) <= 1
        ):
            from . import github

            try:
                (repository + branch + commit).encode()
            except UnicodeEncodeError:
                raise ValueError(
                    "Repository, branch and commit must be UTF-8."
                ) from None
            try:
                if rest:
                    rest[0].encode()
            except UnicodeEncodeError:
                raise ValueError("Platforms must be UTF-8.") from None
            github.stage(repository, branch, commit, Path(destination), *rest)
        case _:
            raise ValueError(
                "Usage: packaging stage <repository> <branch> <commit> <destination> [platforms] | packaging store | packaging aur ... | packaging bundle ... | packaging build-libmpv <directory> | packaging pack-frontend <binary> <target> | packaging pack-rife <binary> <source> <target>"
            )


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (
        OSError,
        ValueError,
        RuntimeError,
        BadZipFile,
        KeyError,
        TypeError,
    ) as error:
        sys.exit(f"Error: {error}")
