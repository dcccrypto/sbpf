#!/usr/bin/env bash
. ./get.sh "$1"
trap finish EXIT
cp -R sbpf plain
for p in 1 2; do git -C sbpf apply ../$p.patch >>logs/apply.txt 2>&1 || echo "patch $p failed" >>logs/apply.txt; done
(cd sbpf && cargo test --test execution) >logs/execution.txt 2>&1; echo "exit $?" >>logs/execution.txt
(cd programs && cargo build --release) >logs/build.txt 2>&1; echo "exit $?" >>logs/build.txt
for seed in 1 2 3 4; do programs/target/release/programs $seed 720 >logs/programs-$seed.txt 2>&1 & done; wait
rustup toolchain install nightly --profile minimal >/dev/null 2>&1
cd plain
cargo +nightly fuzz build >../logs/fuzz-build.txt 2>&1; echo "exit $?" >>../logs/fuzz-build.txt
for target in smart-jit-diff smarter-jit-diff; do
  for n in 1 2; do
    mkdir -p corpus-$target-$n
    cargo +nightly fuzz run $target corpus-$target-$n -- -max_total_time=720 -max_len=4096 -len_control=20 >../logs/fuzz-$target-$n.txt 2>&1 &
  done
done; wait
cp -R fuzz/artifacts ../logs/ 2>/dev/null
cd ..
