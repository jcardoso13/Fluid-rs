#!/usr/bin/env bash
# Regenerates the golden output files in tests/cases from the reference .NET
# Fluid implementation (the "oracle").
#
# Each case is rendered with tests/cases/<name>.json when present, otherwise
# tests/cases/default.json. Successful renders produce <name>.expected; cases
# that raise produce <name>.error containing the failure kind and message.
set -u

ORACLE="${ORACLE:-/tmp/opencode/oracle/bin/Debug/net10.0/oracle}"
CASES="$(cd "$(dirname "$0")/cases" && pwd)"

if [[ ! -x "$ORACLE" ]]; then
    echo "oracle not found at $ORACLE (build /tmp/opencode/oracle first)" >&2
    exit 1
fi

export TZ=UTC
failures=0
for case in "$CASES"/*.liquid; do
    name="$(basename "$case" .liquid)"
    ctx="$CASES/default.json"
    [[ -f "$CASES/$name.json" ]] && ctx="$CASES/$name.json"

    err="$(mktemp)"
    if "$ORACLE" --file "$case" --context "$ctx" --root "$CASES" > "$CASES/$name.expected" 2> "$err"; then
        rm -f "$CASES/$name.error"
        echo "ok $name"
    else
        rm -f "$CASES/$name.expected"
        first_line="$(head -1 "$err")"
        case "$first_line" in
            "PARSE ERROR: "*)
                printf 'PARSE: %s\n' "${first_line#PARSE ERROR: }" > "$CASES/$name.error"
                ;;
            *)
                message="$(printf '%s' "$first_line" | sed -E 's/^Unhandled exception\. [A-Za-z0-9_.]*Exception: //')"
                printf 'RUNTIME: %s\n' "$message" > "$CASES/$name.error"
                ;;
        esac
        echo "error $name ($(cat "$CASES/$name.error"))"
    fi
    rm -f "$err"
done

exit $failures
