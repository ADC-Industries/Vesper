#!/bin/sh
# Vesper Transept's .deb, after installing: the Stream Deck udev rule
# (/usr/lib/udev/rules.d/60-vesper-transept-streamdeck.rules) takes effect for decks already
# plugged in.
set -e
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules || true
  udevadm trigger --subsystem-match=hidraw --action=change || true
fi
exit 0
