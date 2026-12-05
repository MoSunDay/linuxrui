#!/bin/bash
# Launch Phase R (review re-run) in the ci-repro-snap:b0 clean room (same mounts as start-verify2.sh).
docker rm -f ci-repro-review >/dev/null 2>&1
exec docker run --rm --name ci-repro-review \
  -v /data2/linuxrui:/src:ro \
  -v /data/caches/vendor-m4:/vendor:ro \
  -v /data/caches/.rustup/toolchains/1.97.1-x86_64-unknown-linux-gnu:/sysroot:ro \
  -v /data/caches/ci-repro/target:/target \
  -v /data/caches/ci-repro/out:/out \
  ci-repro-snap:b0 bash /out/review.sh
