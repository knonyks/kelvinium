#!/bin/bash
# Puts the errors of $RUNNER_TEMP/log on the page of the run, where they can be read without signing in.
log=$RUNNER_TEMP/log
[ -f "$log" ] || exit 0
text=$(grep -aE -A6 '^error|panicked at|FAILED|failed:|not found|^test result' "$log" | head -c 3000)
text="$text"$'\n--- end of the log\n'"$(tail -n 25 "$log")"
text=${text//'%'/%25}
text=${text//$'\r'/}
echo "::error::${text//$'\n'/%0A}"
