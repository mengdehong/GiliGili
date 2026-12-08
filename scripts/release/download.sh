#!/usr/bin/env bash
set -euo pipefail

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

(($# == 5)) || fail "Usage: $0 <repository> <workflow> <default-branch> <commit> <destination>"
repo=$1
workflow=$2
branch=$3
commit=$4
destination=$5

[[ ! -e $destination && ! -L $destination ]] || fail "Destination already exists: $destination"

asset_destinations='{
    "giligili-arch-x64.pkg.tar.zst": "release",
    "giligili-aur.tar.gz": "aur",
    "giligili-bin-aur.tar.gz": "aur",
    "giligili-linux-x64.AppImage": "release",
    "giligili-macos-arm64.dmg": "release",
    "giligili-macos-x64.dmg": "release",
    "giligili-windows-x64.exe": "release",
    "giligili-windows-x64.msix": null
}'

run=$(
    gh api --method GET --paginate --slurp "repos/$repo/actions/workflows/$workflow/runs" \
        -f event=workflow_dispatch -f status=success -f "branch=$branch" -f "head_sha=$commit" -f per_page=100 \
        | jq -er --arg branch "$branch" --arg commit "$commit" '
            def positive_integer: type == "number" and . > 0 and floor == .;
            [.[].workflow_runs[]
                | select(.event == "workflow_dispatch" and .status == "completed" and .conclusion == "success"
                    and .head_branch == $branch and .head_sha == $commit)]
            | max_by(.id)
            | if . == null then error("No successful manual build for \($commit) on \($branch)")
              elif (.id | positive_integer) and (.run_attempt | positive_integer) then [.id, .run_attempt] | @tsv
              else error("Invalid build run ID or attempt") end
        '
)
IFS=$'\t' read -r run_id run_attempt <<< "$run"
printf 'Using build run %s, attempt %s, for %s\n' "$run_id" "$run_attempt" "$commit" >&2

artifacts=$(
    gh api --method GET --paginate --slurp "repos/$repo/actions/runs/$run_id/artifacts" -f per_page=100 \
        | jq -er --argjson destinations "$asset_destinations" '
            def positive_integer: type == "number" and . > 0 and floor == .;
            def sha256: type == "string" and test("\\Asha256:[0-9a-fA-F]{64}\\z");
            [.[].artifacts[]]
            | if (map(.name) | sort) != ($destinations | keys) then
                  error("Unexpected build artifact names: \(map(.name) | sort | tojson)")
              else . end
            | map(if .expired != false then error("Artifact is expired or missing expiration status: \(.name)")
                  elif (.id | positive_integer) and (.size_in_bytes | positive_integer) and (.digest | sha256) then .
                  else error("Invalid artifact ID, size or digest: \(.name)") end)
            | if (map(.id) | unique | length) != length then error("Duplicate build artifact IDs")
              else .[] | select($destinations[.name] != null) | [.name, $destinations[.name], .id, .size_in_bytes, (.digest | ltrimstr("sha256:") | ascii_downcase)] | @tsv end
        '
)

staging=$(mktemp -d -- "${destination}.XXXXXX")
trap 'rm -rf -- "$staging"' EXIT

mkdir -- "$staging/release" "$staging/aur"

while IFS=$'\t' read -r name directory id size digest; do
    file=$staging/$directory/$name
    gh api --method GET "repos/$repo/actions/artifacts/$id/zip" > "$file"
    actual_size=$(stat -c %s -- "$file")
    [[ $actual_size == "$size" ]] || fail "Incorrect size for $name: expected $size, got $actual_size"
    actual_digest=$(sha256sum < "$file")
    [[ ${actual_digest%% *} == "$digest" ]] || fail "SHA-256 mismatch for $name"
done <<< "$artifacts"

gh api --method GET "repos/$repo/actions/runs/$run_id" \
    | jq -e --argjson attempt "$run_attempt" \
        '.run_attempt == $attempt and .status == "completed" and .conclusion == "success"' >/dev/null \
    || fail "Build run $run_id is no longer successful at attempt $run_attempt"

mv -T -- "$staging" "$destination"
printf '%s:%s\n' "$run_id" "$run_attempt"
