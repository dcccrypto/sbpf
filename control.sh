#!/usr/bin/env bash
. ./get.sh "$1"
trap finish EXIT
python3 plant/plant.py sbpf && python3 plant/plant_rust.py sbpf || echo "not planted" >logs/apply.txt
(cd programs && cargo build --release) >logs/build.txt 2>&1; echo "exit $?" >>logs/build.txt
printf '%s\n' 0 $(seq 1 28) $(seq 30 37) $(seq 39 42) $(seq 50 55) |
  FAULT= xargs -P 4 -I{} sh -c 'FAULT={} timeout 150 programs/target/release/programs 9 60 >logs/fault-{}.txt 2>&1; echo "exit $?" >>logs/fault-{}.txt'
for f in logs/fault-*.txt; do echo "$f $(grep -c ^DIFFERENT $f) $(grep -a '^programs by\|^exit' $f | tr '\n' ' ')"; done >logs/faults.txt
for f in logs/fault-*.txt; do head -c 6000 $f >$f.head; rm $f; done
