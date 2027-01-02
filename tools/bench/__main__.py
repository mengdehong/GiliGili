import subprocess
import sys

from .cli import parse_args, run


def main():
    try:
        run(parse_args())
    except KeyboardInterrupt:
        print("Error: benchmark interrupted", file=sys.stderr)
        return 130
    except (
        OSError,
        RuntimeError,
        ValueError,
        TypeError,
        LookupError,
        EOFError,
        subprocess.SubprocessError,
    ) as error:
        print(f"Error: {error}", file=sys.stderr)
        cause = error.__cause__
        while cause:
            print(f"Caused by: {cause}", file=sys.stderr)
            cause = cause.__cause__
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
