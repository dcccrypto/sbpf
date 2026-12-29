#!/usr/bin/env bash
. ./get.sh "$1"
trap finish EXIT
cp cert.pem /tmp/
for p in 1 2; do git -C sbpf apply ../$p.patch >>logs/lint.txt 2>&1 || echo "patch $p failed" >>logs/lint.txt; done
cd sbpf
rustup component add clippy rustfmt >/dev/null 2>&1
{ cargo fmt --all -- --check; echo "fmt exit $?"; RUSTFLAGS=-Dwarnings cargo clippy --locked --tests; echo "clippy exit $?"; RUSTFLAGS=-Dwarnings cargo clippy --locked --tests --features tracer,debugger,runtime-dev; echo "clippy features exit $?"; cargo test --test execution every_register; cargo test --features tracer,debugger,runtime-dev --test execution every_register; } >>../logs/lint.txt 2>&1
cd ..
