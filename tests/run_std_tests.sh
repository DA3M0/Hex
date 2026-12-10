#!/usr/bin/env bash
# Hex V0 minimal std integration test runner.
# Usage: ./tests/run_std_tests.sh
# Requires: cargo (to build the compiler)

set -u
cd "$(dirname "$0")/.."

HEX=./target/release/hex
PASS=0
FAIL=0

say() { printf '%s\n' "$*"; }

build() {
    cargo build --release 2>&1 | grep -E "^error" && { say "FATAL: compiler build failed"; exit 1; }
    [ -x "$HEX" ] || { say "FATAL: compiler binary missing"; exit 1; }
}

# cargo unit tests
unit_tests() {
    say "== cargo unit tests =="
    if cargo test --release 2>&1 | grep -q "test result: ok"; then
        say "PASS cargo unit tests"
        PASS=$((PASS+1))
    else
        say "FAIL cargo unit tests"
        FAIL=$((FAIL+1))
    fi
}

# std test suite via the built-in test runner
std_suite() {
    say "== std test suite (hex test) =="
    if "$HEX" test tests/std_tests.hex >/dev/null 2>&1; then
        say "PASS tests/std_tests.hex"
        PASS=$((PASS+1))
    else
        say "FAIL tests/std_tests.hex"
        FAIL=$((FAIL+1))
    fi
}

# example: name, expected exit code
run_example() {
    local name="$1" want="$2"
    if ! "$HEX" build "examples/$name.hex" -o "/tmp/hex-it-$name" --profile hosted 2>/dev/null; then
        say "FAIL build $name"
        FAIL=$((FAIL+1))
        return
    fi
    "/tmp/hex-it-$name" >/dev/null 2>&1
    local got=$?
    if [ "$got" = "$want" ]; then
        say "PASS $name (exit=$got)"
        PASS=$((PASS+1))
    else
        say "FAIL $name (want exit=$want, got $got)"
        FAIL=$((FAIL+1))
    fi
}

# bare-metal smoke: minimal.hex must build for the bare profile
bare_smoke() {
    say "== bare profile smoke =="
    if "$HEX" build examples/minimal.hex -o /tmp/hex-it-bare --profile bare 2>/dev/null; then
        say "PASS bare build minimal.hex"
        PASS=$((PASS+1))
    else
        say "FAIL bare build minimal.hex"
        FAIL=$((FAIL+1))
    fi
}

build
unit_tests
std_suite

run_example hello 0
run_example std_showcase 0
run_example string_ops 0
run_example sync_ops 0
run_example time_ops 0
run_example net_ops 0
run_example fs_ops 0
run_example alloc_ops 0
run_example process_args 1   # returns argc (1 without extra args)
run_example simple_loop 6    # sum of 1..3

bare_smoke

say ""
say "results: $PASS passed, $FAIL failed"
[ "$FAIL" = 0 ]
