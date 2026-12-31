#!/usr/bin/env bash
# Archive Workbook and upload it to App Store Connect for TestFlight, signed as Bird Street Exotics, LLC (team
# 96A2DBRK62). The build number is a UTC timestamp, so every upload is unique and newer than the last.
#   ios/scripts/testflight.sh
#
# Requires a team key file, gh and a logged-in macOS session. See ../TestFlightUpdates/README.md.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
source "$here/../TestFlightUpdates/Release/feed.sh" workbook
archive="${TMPDIR:-/tmp}/workbook-testflight/Workbook.xcarchive"
if [[ "${1:-}" == "--resume" ]]; then
  queue_testflight "${2:-$archive}" com.birdstreetexotics.workbook.app
  exit
fi

out="${TMPDIR:-/tmp}/workbook-testflight"
build="$(date -u +%Y%m%d%H%M)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"

cd "$here/.."
xcodegen generate >/dev/null
rm -rf "$out" && mkdir -p "$out"
echo "Archiving build ${build}…"
xcodebuild -project Workbook.xcodeproj -scheme Workbook -configuration Release \
  -destination "generic/platform=iOS" -archivePath "$out/Workbook.xcarchive" \
  -allowProvisioningUpdates -authenticationKeyPath "$ASC_KEY_PATH" \
  -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID" \
  CURRENT_PROJECT_VERSION="$build" archive -quiet
echo "Exporting a signed .ipa…"
xcodebuild -exportArchive -archivePath "$out/Workbook.xcarchive" \
  -exportOptionsPlist "$here/ExportOptions-Export.plist" -exportPath "$out/ipa" -quiet
echo "Uploading to App Store Connect with API key ${ASC_KEY_ID}…"
upload_testflight "$out/ipa/Workbook.ipa" "$out/upload.log"
queue_testflight "$archive" com.birdstreetexotics.workbook.app
