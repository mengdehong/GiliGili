#!/usr/bin/env bash
set -euo pipefail

exec "$(dirname -- "$0")/ci.sh" build windows
