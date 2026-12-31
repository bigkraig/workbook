#!/bin/bash
set -eu
label="$1"
created="$2"
env_file="$3"
shift 3
date -u
if (( $(date +%s) - created < 7776000 )); then
    source "$env_file"
    export ASC_KEY_ID ASC_ISSUER_ID
    export ASC_KEY_PATH="${ASC_KEY_PATH:-$HOME/.appstoreconnect/private_keys/AuthKey_${ASC_KEY_ID}.p8}"
    status=0
    python3 -B "$(dirname "$0")/publish.py" "$@" || status=$?
    case "$status" in
        0) echo "Feed current." ;;
        65) echo "Distribution stopped. Check App Store Connect." ;;
        *) echo "Retrying in 15 minutes."; exit "$status" ;;
    esac
fi
unlink "$HOME/Library/LaunchAgents/$label.plist"
launchctl bootout "gui/$(id -u)/$label"
