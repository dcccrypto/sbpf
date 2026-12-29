#!/usr/bin/env bash
mkdir -p logs; { rustc -V; lscpu | grep 'Model name'; } >logs/about.txt
touch check
( time programs/run "$1" 600 ) >logs/programs.txt 2>&1; echo "exit $?" >>logs/programs.txt
tar cz logs | openssl cms -encrypt -aes256 -binary -outform DER -out logs.cms cert.pem; echo done
