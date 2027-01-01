#!/usr/bin/env bash
# Every automated check. Rust is built once, then independent suites run side by side.
# Usage: scripts/check.sh [core|all]   Exits non-zero if anything fails.
set -uo pipefail
cd "$(dirname "$0")/.."; . scripts/env.sh
scope="${1:-all}"; logs="$(mktemp -d)"; names=(); pids=()
run() { local name="$1"; shift; ( "$@" ) >"$logs/$name" 2>&1 & names+=("$name"); pids+=($!); }

packages=(-p sonora-core); [ "$scope" = all ] && packages=(--workspace)
if ! cargo test "${packages[@]}" --no-run --message-format=json 2>"$logs/build" >"$logs/build.json"; then
  grep -E '^(error|warning: unused)' -A12 "$logs/build" | head -80
  node -e 'for (const l of require("fs").readFileSync(process.argv[1],"utf8").split("\n")) { if(!l) continue; const m=JSON.parse(l); if (m.reason==="compiler-message" && m.message.level==="error") console.log(m.message.rendered) }' "$(cygpath -m "$logs/build.json")" | head -120
  echo "FAIL build"; exit 1
fi
node -e 'for (const l of require("fs").readFileSync(process.argv[1],"utf8").split("\n")) { if(!l) continue; const m=JSON.parse(l); if (m.reason==="compiler-message" && m.message.level==="warning") console.log(m.message.rendered) }' "$(cygpath -m "$logs/build.json")" | head -40
while IFS='|' read -r dir exe; do
  exe="$(cygpath -u "$exe")"
  run "rust:$(basename "$exe" .exe | sed 's/-[0-9a-f]*$//')" env -C "$(cygpath -u "$dir")" TS_RS_EXPORT_DIR="$(pwd -W)/src/lib/bindings" TS_RS_LARGE_INT=number CARGO_MANIFEST_DIR="$dir" "$exe"
done < <(node -e 'const p=require("path");for (const l of require("fs").readFileSync(process.argv[1],"utf8").split("\n")) { if(!l) continue; const m=JSON.parse(l); if (m.reason==="compiler-artifact" && m.executable && m.profile.test) console.log(p.dirname(m.manifest_path)+"|"+m.executable) }' "$(cygpath -m "$logs/build.json")")
run fmt cargo fmt --all --check
if [ "$scope" = all ]; then run vitest pnpm exec vitest run --passWithNoTests; fi
bad=0
for i in "${!pids[@]}"; do
  if wait "${pids[$i]}"; then echo "ok    ${names[$i]}  $(grep -hoE '[0-9]+ passed' "$logs/${names[$i]}" | tail -1)"
  else bad=1; echo "FAIL  ${names[$i]}"; grep -vE '^test .* ok$' "$logs/${names[$i]}" | tail -40; fi
done
# These need the type files the Rust tests just wrote, or the build lock they held.
if [ "$scope" = all ]; then
  names=(); pids=()
  run typecheck pnpm exec tsc --noEmit
  run clippy cargo clippy --workspace --all-targets -- -D warnings
  for i in "${!pids[@]}"; do
    if wait "${pids[$i]}"; then echo "ok    ${names[$i]}"; else bad=1; echo "FAIL  ${names[$i]}"; tail -60 "$logs/${names[$i]}"; fi
  done
fi
rm -rf "$logs"; exit $bad
