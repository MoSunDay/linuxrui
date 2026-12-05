#!/bin/bash
docker rm -f ci-repro-harness >/dev/null 2>&1
exec docker run --rm --name ci-repro-harness \
  -v /data2/linuxrui:/src:ro \
  -v /data/caches/vendor-m4:/vendor:ro \
  -v /data/caches/.rustup/toolchains/1.97.1-x86_64-unknown-linux-gnu:/sysroot:ro \
  -v /data/caches/ci-repro/target:/target \
  -v /data/caches/ci-repro/out:/out \
  ci-repro-snap:b0 bash /out/harness.sh
