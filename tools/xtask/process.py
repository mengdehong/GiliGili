import os
import subprocess


def run(args, *, env=None, **kwargs):
    try:
        result = subprocess.run(
            args, check=False, env=None if env is None else os.environ | env, **kwargs
        )
    except OSError as error:
        raise RuntimeError(f"start {args[0]}: {error}") from error
    if result.returncode:
        detail = (
            result.stderr.decode(errors="replace")
            if result.stderr
            else f"exit status: {result.returncode}"
        )
        raise RuntimeError(f"{' '.join(map(str, args))} failed: {detail}")
    return result


def execute(*args, **kwargs):
    run(args, **kwargs)


def read(*args, **kwargs):
    return run(args, capture_output=True, **kwargs).stdout.decode()
