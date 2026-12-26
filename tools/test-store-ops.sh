#!/usr/bin/env bash
# Run the store_ops executor tests (also discovered by the no-argument
# tools-tests run as tools/test_store_ops.py).
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -m unittest discover -s tools -p 'test_store_ops.py'
