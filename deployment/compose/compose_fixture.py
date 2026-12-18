"""Synthetic Docker responses for the bundle installer contract tests."""

FAKE_DOCKER = """#!/bin/sh
echo "$*" >> "$FAKE_DOCKER_LOG"
case "$*" in
    "compose version") echo "Docker Compose version v2.40.0" ;;
    "info --format {{.Architecture}}") echo x86_64 ;;
    "info --format {{.MemTotal}}") echo 17179869184 ;;
    info) ;;
    "compose up --detach --wait --wait-timeout 900 --remove-orphans") ;;
    "compose --profile insights stop mash insights") ;;
    "compose --profile maintenance run --rm --no-deps insights-ownership") ;;
    "compose --profile insights rm --stop --force insights") ;;
    *) echo "unexpected docker $*" >&2; exit 64 ;;
esac
"""
