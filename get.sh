# usage: . get.sh COMMIT, fetches sbpf at this commit into sbpf/
set -uo pipefail
mkdir -p logs
git init -q sbpf && git -C sbpf fetch -q --depth 1 https://github.com/anza-xyz/sbpf "$1" && git -C sbpf checkout -q FETCH_HEAD || exit 2
{ git -C sbpf rev-parse HEAD; rustc -V; lscpu | grep -i 'model name\|^flags' | cut -c1-200; } >logs/about.txt
finish() { tar cz logs | openssl cms -encrypt -aes256 -binary -outform DER -out logs.cms cert.pem; echo done; }
