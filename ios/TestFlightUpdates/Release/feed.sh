#!/bin/bash
# Source before archiving. Use the same team key for post-upload processing.
feed_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
feed_env="${ASC_ENV:-$HOME/.config/$1/asc.env}"
if [[ ! -f "$feed_env" && -z "${ASC_ENV:-}" ]]; then
    feed_env="$HOME/.config/carnet/asc.env"
fi
feed_env="$(cd "$(dirname "$feed_env")" && pwd)/$(basename "$feed_env")"
source "$feed_env"
export ASC_KEY_ID ASC_ISSUER_ID
: "${ASC_KEY_ID:?Missing TestFlight key ID}" "${ASC_ISSUER_ID:?Missing issuer}"
export ASC_KEY_PATH="${ASC_KEY_PATH:-$HOME/.appstoreconnect/private_keys/AuthKey_${ASC_KEY_ID}.p8}"
[[ -r "$ASC_KEY_PATH" ]] || { echo "Missing App Store Connect key" >&2; exit 1; }
command -v gh >/dev/null
gh api --hostname github.com repos/bigkraig/k8s-birdstreetexotics --jq .permissions.push | grep -qx true
python3 -B "$feed_dir/enqueue.py" --check "$feed_env"

# Require both a successful transporter exit and Apple's explicit success marker.
upload_testflight() {
    local ipa="$1" log="$2"
    API_PRIVATE_KEYS_DIR="$(dirname "$ASC_KEY_PATH")" xcrun altool --upload-app --type ios \
        -f "$ipa" --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID" 2>&1 | tee "$log"
    grep -q 'UPLOAD SUCCEEDED' "$log" || { echo "Upload not confirmed. See $log" >&2; return 1; }
}

queue_testflight() {
    python3 -B "$feed_dir/enqueue.py" "$feed_env" "$1" "$2"
}
