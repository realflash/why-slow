#!/bin/bash
# why-slow-watcher - Monitors system pressure and launches why-slow when
# resource usage crosses configurable thresholds.
#
# Intended to be run as a user background service (e.g. via systemd user
# service or cron @reboot). Reads /proc/pressure/ files and compares against
# thresholds from the why-slow settings database or defaults.

set -euo pipefail

APP="${WHY_SLOW_APP:-why-slow}"
DB_PATH="${WHY_SLOW_DB:-$HOME/.local/share/why-slow/definitions.db}"
CPU_THRESHOLD="${WHY_SLOW_CPU_THRESHOLD:-85}"
MEM_THRESHOLD="${WHY_SLOW_MEM_THRESHOLD:-90}"
CHECK_INTERVAL="${WHY_SLOW_CHECK_INTERVAL:-10}"

is_running() {
    pgrep -x "$APP" >/dev/null 2>&1
}

read_pressure_avg10() {
    local file="$1"
    local line
    line=$(grep "^some " "$file" 2>/dev/null || true)
    echo "$line" | grep -oP 'avg10=\K[0-9.]+' || echo "0"
}

should_launch() {
    local cpu_pressure mem_pressure
    cpu_pressure=$(read_pressure_avg10 /proc/pressure/cpu)
    mem_pressure=$(read_pressure_avg10 /proc/pressure/memory)

    # Convert percentage strings to comparable values (e.g. "0.075" = 7.5%)
    local cpu_pct mem_pct
    cpu_pct=$(echo "$cpu_pressure * 100" | bc -l 2>/dev/null || echo "0")
    mem_pct=$(echo "$mem_pressure * 100" | bc -l 2>/dev/null || echo "0")

    local launch=0
    if (( $(echo "$cpu_pct >= $CPU_THRESHOLD" | bc -l 2>/dev/null || echo "0") )); then
        launch=1
    fi
    if (( $(echo "$mem_pct >= $MEM_THRESHOLD" | bc -l 2>/dev/null || echo "0") )); then
        launch=1
    fi

    [ "$launch" -eq 1 ]
}

main() {
    while true; do
        if ! is_running && should_launch; then
            nohup "$APP" >/dev/null 2>&1 &
        fi
        sleep "$CHECK_INTERVAL"
    done
}

main "$@"
