#!/usr/bin/env bash
set -euo pipefail
mode="${1:?core, full, or attach required}"
version="${TAG#v}"
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$mode" == full && "$CHANNEL" == stable || "$mode" == core && "$CHANNEL" == nightly || "$mode" == attach && "$CHANNEL" == nightly ]]
repo="$GITHUB_REPOSITORY"
releases() { gh api --paginate "repos/$repo/releases?per_page=100" | jq -s '[.[][]]'; }
assets() { gh api "repos/$repo/releases/$1/assets?per_page=100"; }
verify_tag() { gh api "repos/$repo/git/ref/tags/$TAG" | jq -e --arg sha "$GITHUB_SHA" '.object.type=="commit" and .object.sha==$sha' >/dev/null; }
verify_release() { node scripts/verify-release-assets.mjs "$1" "$2"; }

releases > releases.json
matches=$(jq --arg tag "$TAG" '[.[]|select(.tag_name==$tag)]' releases.json)
count=$(jq 'length' <<< "$matches")
[[ "$count" -le 1 ]] || { echo "Duplicate releases for $TAG"; exit 1; }
if tag=$(gh api "repos/$repo/git/ref/tags/$TAG" --jq .object.sha 2>/dev/null); then
  [[ "$tag" == "$GITHUB_SHA" ]] || { echo "Existing tag points to another commit"; exit 1; }
fi
release_id=""
published=false
if [[ "$count" == 1 ]]; then
  release_id=$(jq -r '.[0].id' <<< "$matches")
  jq -e --arg sha "$GITHUB_SHA" --arg channel "$CHANNEL" '.[0].target_commitish==$sha and .[0].prerelease==($channel=="nightly")' <<< "$matches" >/dev/null
  published=$(jq -r '.[0].draft|not' <<< "$matches")
fi

# Never rebuild or overwrite an already-published platform's assets.
# Re-download exact release bytes, verify their remote digests and signatures,
# and verify every updater entry before resuming a same-version Mac attachment.
if [[ "$published" == true ]]; then
  verify_tag
  mkdir existing
  gh release download "$TAG" --repo "$repo" --dir existing
  assets "$release_id" > existing-assets.json
  verify_release existing existing-assets.json
  size=$(jq '.platforms|length' existing/latest.json)
  case "$size" in 7) existing_mode=core;; 11) existing_mode=full;; *) echo "Unexpected existing manifest"; exit 1;; esac
  if [[ "$CHANNEL" == stable && "$existing_mode" != full ]]; then echo "Stable is incomplete"; exit 1; fi
  node scripts/assemble-release.mjs existing verified-existing "$version" "$existing_mode" existing/latest.json
  # Only the three expected Mac assets may have been uploaded prior to a
  # cancelled attach job. The core updater manifest still advertises core only.
  for file in existing/*; do
    name="${file##*/}"
    if [[ -f "verified-existing/$name" ]]; then continue; fi
    [[ "$existing_mode" == core && "$CHANNEL" == nightly ]] || { echo "Unexpected release asset $name"; exit 1; }
    case "$name" in Shipwright_universal.app.tar.gz|Shipwright_universal.app.tar.gz.sig|"Shipwright_${version}_universal.dmg") ;; *) echo "Unexpected release asset $name"; exit 1;; esac
  done
  if [[ "$mode" == attach && "$existing_mode" == core ]]; then
    mkdir -p attach-input/core attach-input/mac
    cp verified-existing/* attach-input/core/
    cp -R platform-artifacts/. attach-input/mac/
    node scripts/assemble-release.mjs attach-input release-output "$version" full existing/latest.json
    rm release-output/notes.md
    # A partially attached Mac asset may only be resumed with exactly the same bytes.
    # Refuse to overwrite assets already present under the published tag.
    mac_assets=(Shipwright_universal.app.tar.gz Shipwright_universal.app.tar.gz.sig "Shipwright_${version}_universal.dmg")
    for name in "${mac_assets[@]}"; do
      if [[ -f "existing/$name" ]]; then cmp "existing/$name" "release-output/$name"; fi
    done
    for name in "${mac_assets[@]}"; do
      if [[ ! -f "existing/$name" ]]; then gh release upload "$TAG" "release-output/$name" --repo "$repo"; fi
    done
    # Verify all signed payload bytes remotely before exposing Mac in the feed.
    cp release-output/latest.json full-feed.json
    cp existing/latest.json release-output/latest.json
    assets "$release_id" > release-assets.json
    verify_release release-output release-assets.json
    mv full-feed.json release-output/latest.json
    verify_tag
    gh release upload "$TAG" release-output/latest.json --clobber --repo "$repo"
    assets "$release_id" > release-assets.json
    verify_release release-output release-assets.json
    manifest="release-output/latest.json"
  else
    manifest="existing/latest.json"
  fi
else
  [[ "$mode" != attach ]] || { echo "Core release must be published before attaching Mac"; exit 1; }
  node scripts/assemble-release.mjs platform-artifacts release-output "$version" "$mode"
  if [[ "$count" == 0 ]]; then
    args=(--draft --target "$GITHUB_SHA" --title "Shipwright $version ($CHANNEL)" --notes-file release-output/notes.md)
    if [[ "$CHANNEL" == nightly ]]; then args+=(--prerelease --latest=false); fi
    gh release create "$TAG" --repo "$repo" "${args[@]}"
  fi
  # The GitHub API can briefly return an untagged draft immediately after
  # creation. Wait for the exact draft, never create a second one on delay.
  release_id=""
  for attempt in {1..5}; do
    candidates=$(releases | jq -c --arg tag "$TAG" '[.[]|select(.tag_name==$tag)]')
    matches=$(jq 'length' <<< "$candidates")
    if [[ "$matches" == 1 ]]; then
      release_id=$(jq -er --arg sha "$GITHUB_SHA" --arg channel "$CHANNEL" '.[0] | select(.draft and .target_commitish==$sha and .prerelease==($channel=="nightly")) | .id' <<< "$candidates")
      break
    fi
    [[ "$matches" == 0 ]] || { echo "Duplicate drafts for $TAG"; exit 1; }
    sleep 2
  done
  [[ -n "$release_id" ]] || { echo "Expected exactly one own draft"; exit 1; }
  gh release edit "$TAG" --repo "$repo" --notes-file release-output/notes.md
  rm release-output/notes.md
  gh release upload "$TAG" release-output/* --clobber --repo "$repo"
  assets "$release_id" > release-assets.json
  verify_release release-output release-assets.json
  if [[ "$CHANNEL" == nightly ]]; then
    gh release edit "$TAG" --repo "$repo" --draft=false --prerelease --latest=false
  else
    newest=$(releases | jq -r '.[]|select((.draft|not) and (.prerelease|not) and (.tag_name|test("^v[0-9]+[.][0-9]+[.][0-9]+$")))|.tag_name' | sort -V | tail -n1)
    if [[ -n "$newest" && "$(printf '%s\n' "$newest" "$TAG" | sort -V | tail -n1)" != "$TAG" ]]; then
      gh release edit "$TAG" --repo "$repo" --draft=false --latest=false
    else
      gh release edit "$TAG" --repo "$repo" --draft=false --latest
    fi
  fi
  manifest="release-output/latest.json"
  verify_tag
fi

if [[ "$CHANNEL" == nightly ]]; then
  # Never move the alias backwards, including when an older queued Mac job finishes.
  releases > releases.json
  alias=$(jq -c '[.[]|select(.tag_name=="nightly")]' releases.json)
  alias_count=$(jq 'length' <<< "$alias")
  [[ "$alias_count" -le 1 ]]
  previous="-"
  if [[ "$alias_count" == 1 ]]; then
    jq -e '.[0].prerelease and (.[0].draft|not)' <<< "$alias" >/dev/null
    alias_id=$(jq -r '.[0].id' <<< "$alias")
    assets "$alias_id" > alias-assets.json
    if jq -e 'length>0' alias-assets.json >/dev/null; then
      mkdir prior-alias
      gh release download nightly --repo "$repo" --dir prior-alias --pattern latest.json
      verify_release prior-alias alias-assets.json
      previous=prior-alias/latest.json
    fi
  fi
  if [[ "$(node scripts/choose-nightly-feed.mjs "$manifest" "$previous" releases.json)" == advance ]]; then
    if [[ "$alias_count" == 0 ]]; then
      gh release create nightly --repo "$repo" --target "$GITHUB_SHA" --prerelease --latest=false --title "Nightly updater feed" --notes "Current verified nightly updater manifest."
      alias_id=$(releases | jq -er '[.[]|select(.tag_name=="nightly" and .prerelease and (.draft|not))]|if length==1 then .[0].id else error("Expected exactly one nightly feed") end')
    fi
    if [[ "$previous" == "-" ]] || ! cmp -s "$manifest" "$previous"; then
      verify_tag
      gh release upload nightly "$manifest" --clobber --repo "$repo"
    fi
    mkdir verified-alias
    cp "$manifest" verified-alias/latest.json
    assets "$alias_id" > alias-assets.json
    verify_release verified-alias alias-assets.json
  else
    echo "A newer or more complete verified nightly feed already exists; leaving it unchanged."
  fi
fi
verify_tag
