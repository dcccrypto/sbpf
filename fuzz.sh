#!/usr/bin/env bash
. ./get.sh "$1"
trap finish EXIT
rustup toolchain install nightly --profile minimal >/dev/null 2>&1
cd sbpf
T="--target x86_64-unknown-linux-gnu"
cargo +nightly fuzz build $T >../logs/fuzz-build.txt 2>&1; echo "exit $?" >>../logs/fuzz-build.txt
for target in smart-jit-diff smarter-jit-diff; do
  for n in 1 2; do
    mkdir -p corpus-$target-$n
    cargo +nightly fuzz run $T $target corpus-$target-$n -- -max_total_time=900 -max_len=4096 -len_control=20 >../logs/fuzz-$target-$n.txt 2>&1 &
  done
done; wait
cp -R fuzz/artifacts ../logs/ 2>/dev/null
cd ..
