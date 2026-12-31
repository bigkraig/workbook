# TestFlight updates

## Standard iPhone release

Use `ios/scripts/testflight.sh` from the app repository on a logged-in Mac. Every successful upload targets **all existing TestFlight groups**, including public groups. Set `TESTFLIGHT_NOTES` to the tester instructions before running. Existing Apple notes take precedence. Otherwise the script supplies a short regression check. Spotter still requires a unique build number in project.yml.

Use Xcode, XcodeGen, system Python 3 and Ruby, and GitHub CLI authenticated for write access to bigkraig/k8s-birdstreetexotics. Set `ASC_ENV` to an absolute path to a trusted shell file with ASC_KEY_ID, ASC_ISSUER_ID and optionally ASC_KEY_PATH. Defaults to the app's ~/.config directory, falling back to ~/.config/carnet/asc.env. Keep the team key in ~/.appstoreconnect/private_keys for altool. The team key needs access to the app and TestFlight distribution. Credentials stay on the Mac.

A per-build macOS LaunchAgent checks immediately and every 15 minutes while logged in, across restarts. Keep this checkout and key file in place. Check the printed log in ~/Library/Logs. Apple may require beta review information or export compliance before distribution. Fix missing information in App Store Connect. To recover a failed queue or resume an already uploaded release, run `ios/scripts/testflight.sh --resume /path/to/App.xcarchive`. This also distributes that build to all groups. Jobs retire on completion, rejection or after 90 days.

Only matching, valid iOS builds in testing across every group reach the public feed. GitHub updates manifests/landing/testflight.yaml on main with optimistic concurrency. Argo CD projects the ConfigMap into nginx. Verify the JSON at https://birdstreetexotics.com/testflight/<bundle-id>.json after sync. No signing keys or tester identifiers belong there. Expired builds are ignored. If access is revoked early, replace the entry with `{}` through GitOps. The common feed cannot distinguish individual testers.

## Integration and checks

The canonical package lives in carnet/ios/TestFlightUpdates. Run `carnet/ios/scripts/sync-testflight.sh` from the workspace to refresh standalone copies, then repeat with `--check`. Commit the resulting files with each app. For another app, add it to the sync list, link the local package to the iPhone app target in XcodeGen, attach `.testFlightUpdates()` once at the window root, source Release/feed.sh with the app config name before archiving and call `queue_testflight "$archive" "$bundle"` only after confirmed upload. Disable automatic build renumbering during export.

Run `swift test` and `python3 -B -m unittest discover -s Release` in this directory, then build the Release app. Only verified sandbox App Store transactions without a development profile enable prompts. A foreground check runs at most once per 15 minutes per session. Remind Me Later persists for 24 hours. Update Now opens the app in TestFlight for installation. The first beta with this package can prompt for subsequent builds.
