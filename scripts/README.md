# Release configuration

Shipwright uses its own Tauri updater key. Keep the private key out of Git, chat, logs and artifacts. Configure repository secrets `TAURI_SIGNING_PRIVATE_KEY` and (if password-protected) `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and repository variable `SHIPWRIGHT_UPDATE_PUBKEY` with the corresponding **public** key. Securely back up the private key and password offline; loss of this key requires a manual updater transition.

Every push to feature/testing creates a nightly package. Main packages are dispatched manually; set publish=true only for a reviewed stable release. Version includes the workflow run number. All published packages must be signed; missing signing configuration produces development artifacts only. The release is published after all platform updater entries exist, to avoid an incomplete feed.

The updater uses the installed build's channel-specific feed and checks its embedded public key. The private repository cannot serve anonymous updates; check fails without an authorized distribution endpoint. No bundled access token. Portable Windows copies never invoke the installed edition updater; use the independently signed portable ZIP and preserve Shipwright-data during manual replacement. The app displays release notes before a user-triggered installation.
