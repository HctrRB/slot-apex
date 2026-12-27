#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="${SLOT_APEX_IMAGE:-slot-apex-builder:latest}"
CACHE_VOL="slot-apex-cargo-cache"

docker run --rm \
  -v "$REPO_DIR:/src" \
  -v "${CACHE_VOL}:/usr/local/cargo/registry" \
  -v "${CACHE_VOL}-git:/usr/local/cargo/git" \
  -w /src \
  "$IMAGE" \
  "$@"
