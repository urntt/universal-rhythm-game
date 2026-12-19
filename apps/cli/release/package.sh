#!/usr/bin/env bash
# Keep the original packaging entry point for maintainers and the release workflow.
set -euo pipefail
exec "${PYTHON:-python3}" -B "$(dirname "$0")/package.py" "$@"
