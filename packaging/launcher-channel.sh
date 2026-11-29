#!/usr/bin/env bash
# Writes the Launcher's starting configuration with the GitHub release channel the package is
# released on: `launcher-channel.sh <launcher.json> <out>`. VESPER_RELEASE_CHANNEL (set by
# scripts/release.sh: `beta` for a GitHub pre-release) puts `"github": {"channel": "beta"}` in
# it, so a Launcher installed from a beta release finds the beta releases it came with (with
# the default `stable` it found nothing while every release was a beta: 0.3.0). Unset or
# `stable`: the file is copied as it is.
set -euo pipefail
src="$1" out="$2"
case "${VESPER_RELEASE_CHANNEL:-stable}" in
  stable) cp "$src" "$out" ;;
  beta) python3 -I - "$src" "$out" <<'PY'
import json, sys
c = json.load(open(sys.argv[1], encoding="utf-8"))
c.setdefault("github", {})["channel"] = "beta"
open(sys.argv[2], "w", encoding="utf-8").write(json.dumps(c, indent=2) + "\n")
PY
  ;;
  *) echo "VESPER_RELEASE_CHANNEL must be stable or beta, not ${VESPER_RELEASE_CHANNEL}" >&2; exit 2 ;;
esac
